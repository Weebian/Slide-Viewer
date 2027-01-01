//! Reads a .pptx into memory as raw parts and resolves relationships.
use std::{collections::HashMap, error::Error, fs::File, io::Read};

pub type Res<T> = Result<T, Box<dyn Error>>;
const CAP: u64 = 200 << 20;
const TOTAL: u64 = 1 << 30;

pub struct Deck {
    pub parts: HashMap<String, Vec<u8>>,
    pub slides: Vec<String>,
    pub size: (f32, f32), // points
}

impl Deck {
    pub fn open(path: &str) -> Res<Deck> {
        let mut z = zip::ZipArchive::new(File::open(path)?)?;
        let (mut parts, mut total) = (HashMap::new(), 0);
        for i in 0..z.len() {
            let f = z.by_index(i)?;
            let name = f.name().to_string();
            let mut data = Vec::new();
            f.take(CAP + 1).read_to_end(&mut data)?;
            total += data.len() as u64;
            if data.len() as u64 > CAP || total > TOTAL { return Err("file is too large".into()); }
            parts.insert(name, data);
        }
        let mut d = Deck { parts, slides: vec![], size: (720.0, 405.0) };
        let main = "ppt/presentation.xml";
        let rels = d.rels(main);
        let doc = roxmltree::Document::parse(d.text(main))?;
        let (mut slides, mut size) = (vec![], d.size);
        for n in doc.descendants() {
            match n.tag_name().name() {
                "sldSz" => {
                    let v = |k| n.attribute(k).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 12700.0);
                    if let (Some(w), Some(h)) = (v("cx"), v("cy")) { size = (w.max(1.0), h.max(1.0)); }
                }
                "sldId" => {
                    let rid = n.attributes().find(|a| a.name() == "id" && a.namespace().is_some());
                    if let Some(r) = rid.and_then(|a| rels.get(a.value())) { slides.push(r.0.clone()); }
                }
                _ => {}
            }
        }
        if slides.is_empty() { return Err("no slides found".into()); }
        d.slides = slides;
        d.size = size;
        Ok(d)
    }

    pub fn text(&self, name: &str) -> &str {
        self.parts.get(name).and_then(|d| std::str::from_utf8(d).ok()).unwrap_or("<none/>")
    }

    /// Relationship id -> (part name, relationship type).
    pub fn rels(&self, part: &str) -> HashMap<String, (String, String)> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let xml = self.text(&format!("{dir}/_rels/{file}.rels"));
        let Ok(doc) = roxmltree::Document::parse(xml) else { return HashMap::new() };
        doc.descendants().filter_map(|n| {
            let target = n.attribute("Target")?;
            let mut path: Vec<&str> = if target.starts_with('/') { vec![] } else { dir.split('/').collect() };
            for s in target.split('/') {
                match s { ".." => { path.pop(); } "" | "." => {} s => path.push(s) }
            }
            Some((n.attribute("Id")?.to_string(), (path.join("/"), n.attribute("Type")?.to_string())))
        }).collect()
    }

    pub fn related(&self, part: &str, kind: &str) -> String {
        self.rels(part).into_values().find(|r| r.1.ends_with(kind)).map(|r| r.0).unwrap_or_default()
    }
}
