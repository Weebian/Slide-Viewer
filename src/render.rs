//! Draws one slide with Skia, including what it inherits from layout and master.
use crate::{anim::{Anim, Look}, deck::Deck};
use ::image::{codecs::gif::GifDecoder, AnimationDecoder};
use roxmltree::{Document, Node};
use skia_safe::{textlayout::*, *};
use std::{collections::HashMap, io::Cursor, time::Duration};

type N<'a> = Node<'a, 'a>;
fn kid<'a>(n: N<'a>, name: &str) -> Option<N<'a>> { n.children().find(|c| c.tag_name().name() == name) }
fn find<'a>(n: N<'a>, name: &str) -> Option<N<'a>> { n.descendants().find(|c| c.tag_name().name() == name) }
fn num(n: Option<N>, a: &str) -> Option<f32> { n?.attribute(a)?.parse().ok() }

struct Gif { frames: ::image::Frames<'static>, data: Vec<u8>, current: Image, due: Duration }

fn gif_frames(data: &[u8]) -> Option<::image::Frames<'static>> {
    Some(GifDecoder::new(Cursor::new(data.to_vec())).ok()?.into_frames())
}
fn next_frame(frames: &mut ::image::Frames<'static>) -> Option<(Image, Duration)> {
    let f = frames.next()?.ok()?;
    let delay = Duration::from(f.delay());
    let delay = if delay.as_millis() < 20 { Duration::from_millis(100) } else { delay };
    let b = f.into_buffer();
    let info = ImageInfo::new((b.width() as i32, b.height() as i32), ColorType::RGBA8888, AlphaType::Unpremul, None);
    Some((images::raster_from_data(&info, Data::new_copy(b.as_raw()), b.width() as usize * 4)?, delay))
}

#[derive(Default)]
pub struct Cache { stills: HashMap<String, Image>, gifs: HashMap<String, Gif> }

impl Cache {
    /// Advances GIFs to `now` (time on this slide). True if a redraw is needed.
    pub fn tick(&mut self, now: Duration) -> bool {
        let mut changed = false;
        for g in self.gifs.values_mut() {
            if now < g.due { continue; }
            let next = next_frame(&mut g.frames).or_else(|| {
                g.frames = gif_frames(&g.data)?;
                next_frame(&mut g.frames)
            });
            if let Some((img, delay)) = next {
                g.current = img;
                g.due = (g.due + delay).max(now);
                changed = true;
            }
        }
        changed
    }
    fn image(&mut self, deck: &Deck, part: &str) -> Option<Image> {
        if deck.parts.get(part)?.starts_with(b"GIF8") {
            if !self.gifs.contains_key(part) {
                let data = deck.parts.get(part)?.clone();
                let mut frames = gif_frames(&data)?;
                let (current, due) = next_frame(&mut frames)?;
                self.gifs.insert(part.into(), Gif { frames, data, current, due });
            }
            return Some(self.gifs[part].current.clone());
        }
        if !self.stills.contains_key(part) {
            let img = Image::from_encoded(Data::new_copy(deck.parts.get(part)?))?;
            self.stills.insert(part.into(), img);
        }
        self.stills.get(part).cloned()
    }
}

struct Theme { colors: HashMap<String, u32>, map: HashMap<String, String>, major: String, minor: String }

impl Theme {
    fn load(deck: &Deck, master: &str, m: N) -> Theme {
        let mut t = Theme { colors: HashMap::new(), map: HashMap::new(), major: "Arial".into(), minor: "Arial".into() };
        if let Some(c) = find(m, "clrMap") {
            t.map = c.attributes().map(|a| (a.name().into(), a.value().into())).collect();
        }
        let part = deck.related(master, "/theme");
        let Ok(d) = Document::parse(deck.text(&part)) else { return t };
        if let Some(s) = find(d.root_element(), "clrScheme") {
            for c in s.children().filter(|c| c.is_element()) {
                let v = c.first_element_child().and_then(|v| v.attribute("lastClr").or(v.attribute("val")));
                if let Some(v) = v.and_then(|v| u32::from_str_radix(v, 16).ok()) {
                    t.colors.insert(c.tag_name().name().into(), v);
                }
            }
        }
        let font = |n| find(d.root_element(), n).and_then(|f| kid(f, "latin")).and_then(|l| l.attribute("typeface"));
        if let Some(f) = font("majorFont") { t.major = f.into(); }
        if let Some(f) = font("minorFont") { t.minor = f.into(); }
        t
    }
    /// Colour of a fill element such as solidFill.
    fn color(&self, fill: N) -> Option<Color> {
        let c = fill.first_element_child()?;
        let v = c.attribute("val")?;
        let rgb = match c.tag_name().name() {
            "srgbClr" => u32::from_str_radix(v, 16).ok()?,
            "schemeClr" => *self.colors.get(self.map.get(v).map(String::as_str).unwrap_or(v))?,
            "prstClr" => if v == "white" { 0xffffff } else { 0 },
            _ => return None,
        };
        let pct = |n, d| num(kid(c, n), "val").map_or(d, |x| x / 100000.0);
        let (m, o) = (pct("lumMod", 1.0), pct("lumOff", 0.0));
        let ch = |s: u32| (((rgb >> s) & 255) as f32 * m + o * 255.0).clamp(0.0, 255.0) as u8;
        Some(Color::from_argb((pct("alpha", 1.0) * 255.0) as u8, ch(16), ch(8), ch(0)))
    }
}

fn placeholder<'a>(root: N<'a>, ph: N) -> Option<N<'a>> {
    let kind = |p: N| match p.attribute("type") {
        Some("ctrTitle") => "title".to_string(),
        Some("subTitle") | Some("obj") | None => "body".to_string(),
        Some(t) => t.to_string(),
    };
    let all: Vec<_> = root.descendants().filter(|n| n.tag_name().name() == "sp")
        .filter_map(|s| Some((s, find(s, "ph")?))).collect();
    all.iter().find(|(_, p)| ph.attribute("idx").is_some() && p.attribute("idx") == ph.attribute("idx"))
        .or_else(|| all.iter().find(|(_, p)| kind(*p) == kind(ph))).map(|x| x.0)
}

pub struct View<'a> { pub anim: &'a Anim, pub step: usize, pub t: f32 }

/// Embedded video and sound on a slide: shape id, part name, video area in points.
pub fn media(deck: &Deck, index: usize) -> Vec<(String, String, Option<[f32; 4]>)> {
    let slide = &deck.slides[index];
    let rels = deck.rels(slide);
    let Ok(doc) = Document::parse(deck.text(slide)) else { return vec![] };
    doc.descendants().filter(|n| n.tag_name().name() == "pic").filter_map(|p| {
        let video = find(p, "videoFile").is_some();
        let tag = find(p, "media").or(find(p, "videoFile")).or(find(p, "audioFile"))?;
        let id = tag.attributes().find(|a| matches!(a.name(), "embed" | "link"))?.value();
        let part = rels.get(id)?.0.clone();
        if !deck.parts.contains_key(&part) { return None; }
        let x = find(p, "xfrm")?;
        let v = |n, a| num(kid(x, n), a).unwrap_or(0.0) / 12700.0;
        let area = video.then(|| [v("off", "x"), v("off", "y"), v("ext", "cx"), v("ext", "cy")]);
        Some((find(p, "cNvPr")?.attribute("id")?.to_string(), part, area))
    }).collect()
}

pub fn render(deck: &Deck, index: usize, width: u32, cache: &mut Cache, view: &View) -> slint::Image {
    let scale = width as f32 / deck.size.0;
    let height = (deck.size.1 * scale).round().max(1.0) as u32;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
    let info = ImageInfo::new((width as i32, height as i32), ColorType::RGBA8888, AlphaType::Premul, None);
    if let Some(mut s) = surfaces::wrap_pixels(&info, buf.make_mut_bytes(), width as usize * 4, None) {
        let c = s.canvas();
        c.clear(Color::WHITE);
        c.scale((scale, scale));
        let slide = &deck.slides[index];
        let layout = deck.related(slide, "/slideLayout");
        let master = deck.related(&layout, "/slideMaster");
        let parse = |p: &str| Document::parse(deck.text(p)).ok();
        if let (Some(s), Some(l), Some(m)) = (parse(slide), parse(&layout), parse(&master)) {
            let (s, l, m) = (s.root_element(), l.root_element(), m.root_element());
            let theme = Theme::load(deck, &master, m);
            let pres = parse("ppt/presentation.xml");
            let chain = [(s, slide.as_str()), (l, layout.as_str()), (m, master.as_str())];
            // Background: the nearest one wins.
            if let Some((bg, part)) = chain.iter().find_map(|(r, p)| find(*r, "bg").map(|b| (b, *p))) {
                if let Some(color) = find(bg, "solidFill").or(find(bg, "bgRef")).and_then(|f| theme.color(f)) {
                    c.clear(color);
                }
                let all = Rect::from_wh(deck.size.0, deck.size.1);
                picture(c, deck, part, bg, all, cache);
            }
            let hidden = s.attribute("showMasterSp") == Some("0");
            for (i, (root, part)) in chain.iter().enumerate().rev() {
                if i > 0 && hidden { continue; }
                let Some(tree) = find(*root, "spTree") else { continue };
                let ctx = Ctx { deck, part, slide: i == 0, layout: l, master: m, defaults: pres.as_ref().and_then(|p| find(p.root_element(), "defaultTextStyle")), theme: &theme, view };
                shapes(c, &ctx, tree, i > 0, cache);
            }
        }
    }
    slint::Image::from_rgba8_premultiplied(buf)
}

struct Ctx<'a, 'b> { deck: &'b Deck, part: &'b str, slide: bool, layout: N<'a>, master: N<'a>, defaults: Option<N<'b>>, theme: &'b Theme, view: &'b View<'b> }

fn shapes<'a>(c: &Canvas, x: &Ctx<'a, '_>, tree: N<'a>, inherited: bool, cache: &mut Cache) {
    for shape in tree.children() {
        match shape.tag_name().name() {
            "grpSp" => {
                c.save();
                if let Some(f) = kid(shape, "grpSpPr").and_then(|p| kid(p, "xfrm")) {
                    let v = |n, a| num(kid(f, n), a).unwrap_or(0.0) / 12700.0;
                    c.translate((v("off", "x"), v("off", "y")));
                    c.scale((v("ext", "cx") / v("chExt", "cx").max(0.01), v("ext", "cy") / v("chExt", "cy").max(0.01)));
                    c.translate((-v("chOff", "x"), -v("chOff", "y")));
                }
                shapes(c, x, shape, inherited, cache);
                c.restore();
            }
            "sp" | "pic" | "cxnSp" => {
                let ph = find(shape, "ph");
                if inherited && ph.is_some() { continue; } // placeholders only show through the slide
                let mut from = vec![shape];
                if let Some(ph) = ph { from.extend([placeholder(x.layout, ph), placeholder(x.master, ph)].into_iter().flatten()); }
                draw_shape(c, x, &from, ph, cache);
            }
            _ => {}
        }
    }
}

/// Applies an animation state around a rectangle; restore twice-saved canvas with one restore_to_count.
fn animate(c: &Canvas, k: &Look, r: Rect) -> usize {
    let count = c.save();
    c.translate((k.dx, k.dy));
    if k.zoom != 1.0 {
        c.translate(r.center());
        c.scale((k.zoom, k.zoom));
        c.translate((-r.center_x(), -r.center_y()));
    }
    if k.wipe < 1.0 {
        let mut part = r;
        match k.from {
            8 => part.right = r.left + r.width() * k.wipe,
            2 => part.left = r.right - r.width() * k.wipe,
            1 => part.bottom = r.top + r.height() * k.wipe,
            _ => part.top = r.bottom - r.height() * k.wipe,
        }
        c.clip_rect(part, None, None);
    }
    if k.alpha < 1.0 { c.save_layer_alpha_f(None, k.alpha); }
    count
}

fn picture(c: &Canvas, deck: &Deck, part: &str, node: N, dst: Rect, cache: &mut Cache) {
    let Some(blip) = find(node, "blip") else { return };
    let Some(id) = blip.attributes().find(|a| a.name() == "embed") else { return };
    let Some(img) = deck.rels(part).get(id.value()).and_then(|r| cache.image(deck, &r.0)) else { return };
    let crop = |k| num(find(node, "srcRect"), k).unwrap_or(0.0) / 100000.0;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let src = Rect::new(w * crop("l"), h * crop("t"), w * (1.0 - crop("r")), h * (1.0 - crop("b")));
    let mut paint = Paint::default();
    paint.set_alpha_f(num(kid(blip, "alphaModFix"), "amt").map_or(1.0, |a| a / 100000.0));
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
    c.draw_image_rect_with_sampling_options(img, Some((&src, canvas::SrcRectConstraint::Strict)), dst, sampling, &paint);
}

fn draw_shape(c: &Canvas, ctx: &Ctx, from: &[N], ph: Option<N>, cache: &mut Cache) {
    let (deck, part, theme, view) = (ctx.deck, ctx.part, ctx.theme, ctx.view);
    let Some(x) = from.iter().find_map(|s| kid(*s, "spPr").and_then(|p| kid(p, "xfrm"))) else { return };
    let id = if ctx.slide { find(from[0], "cNvPr").and_then(|n| n.attribute("id")).unwrap_or("") } else { "" };
    let v = |n, a| num(kid(x, n), a).unwrap_or(0.0) / 12700.0;
    let r = Rect::from_xywh(v("off", "x"), v("off", "y"), v("ext", "cx"), v("ext", "cy"));
    let look = view.anim.look(id, None, view.step, view.t, deck.size);
    if look.alpha <= 0.0 { return; }
    let count = animate(c, &look, r);
    c.rotate(num(Some(x), "rot").unwrap_or(0.0) / 60000.0, Some(r.center()));
    let pr = kid(from[0], "spPr");
    c.save();
    let flip = |a| if x.attribute(a) == Some("1") { -1.0 } else { 1.0 };
    c.translate(r.center());
    c.scale((flip("flipH"), flip("flipV")));
    c.translate((-r.center_x(), -r.center_y()));
    if let Some(color) = pr.and_then(|p| kid(p, "solidFill")).and_then(|f| theme.color(f)) {
        c.draw_rect(r, Paint::default().set_color(color));
    }
    if let Some(ln) = pr.and_then(|p| kid(p, "ln")) {
        if let Some(color) = kid(ln, "solidFill").and_then(|f| theme.color(f)) {
            let mut p = Paint::default();
            p.set_color(color).set_style(PaintStyle::Stroke).set_stroke_width(num(Some(ln), "w").unwrap_or(9525.0) / 12700.0);
            c.draw_rect(r, &p);
        }
    }
    picture(c, deck, part, from[0], r, cache);
    c.restore();
    if kid(from[0], "txBody").is_some() { text(c, ctx, r, from, ph, id); }
    c.restore_to_count(count);
}

fn text(c: &Canvas, ctx: &Ctx, r: Rect, from: &[N], ph: Option<N>, id: &str) {
    let (master, theme) = (ctx.master, ctx.theme);
    let bodies: Vec<N> = from.iter().filter_map(|s| kid(*s, "txBody")).collect();
    let body_attr = |a: &str| bodies.iter().find_map(|b| kid(*b, "bodyPr")?.attribute(a));
    let inset = |a, d: f32| body_attr(a).and_then(|v| v.parse().ok()).unwrap_or(d) / 12700.0;
    let (left, top) = (r.left + inset("lIns", 91440.0), r.top + inset("tIns", 45720.0));
    let (right, bottom) = (r.right - inset("rIns", 91440.0), r.bottom - inset("bIns", 45720.0));
    let fit = find(bodies[0], "normAutofit");
    let mut shrink = num(fit, "fontScale").unwrap_or(100000.0) / 100000.0;
    let auto = fit.is_some() && num(fit, "fontScale").is_none();
    let squeeze = 1.0 - num(fit, "lnSpcReduction").unwrap_or(0.0) / 100000.0;
    let title = matches!(ph.and_then(|p| p.attribute("type")), Some("title" | "ctrTitle"));
    let style_name = match ph { Some(_) if title => "titleStyle", Some(_) => "bodyStyle", None => "otherStyle" };
    let mut fonts = FontCollection::new();
    fonts.set_default_font_manager(FontMgr::new(), None);

    let wrap = body_attr("wrap") != Some("none");
    let (blocks, total) = loop {
    let mut counters = [0u32; 9];
    let mut blocks = vec![];
    let mut total = 0.0;
    for p in bodies[0].children().filter(|n| n.tag_name().name() == "p") {
        let own = kid(p, "pPr");
        let level = (num(own, "lvl").unwrap_or(0.0) as usize).min(8);
        let key = format!("lvl{}pPr", level + 1);
        // Paragraph properties, most specific first.
        let mut levels: Vec<N> = own.into_iter().collect();
        levels.extend(bodies.iter().filter_map(|b| kid(*b, "lstStyle").and_then(|l| kid(l, &key))));
        if ph.is_none() { levels.extend(ctx.defaults.and_then(|s| kid(s, &key))); }
        levels.extend(find(master, style_name).and_then(|s| kid(s, &key)));
        let attr = |a: &str| levels.iter().find_map(|l| l.attribute(a));
        let child = |n: &str| levels.iter().find_map(|l| kid(*l, n));
        let margin = attr("marL").and_then(|v| v.parse().ok()).unwrap_or(0.0f32) / 12700.0;
        let indent = attr("indent").and_then(|v| v.parse().ok()).unwrap_or(0.0f32) / 12700.0;

        let run_style = |rpr: Option<N>| {
            let mut chain: Vec<N> = rpr.into_iter().collect();
            chain.extend(levels.iter().filter_map(|l| kid(*l, "defRPr")));
            let attr = |a: &str| chain.iter().find_map(|n| n.attribute(a));
            let size = attr("sz").and_then(|v| v.parse().ok()).unwrap_or(1800.0f32) / 100.0 * shrink;
            let font = chain.iter().find_map(|n| kid(*n, "latin")?.attribute("typeface")).unwrap_or("+mn-lt");
            let font = match font { "+mj-lt" => theme.major.as_str(), "+mn-lt" => theme.minor.as_str(), f => f };
            let color = chain.iter().find_map(|n| kid(*n, "solidFill")).and_then(|f| theme.color(f)).unwrap_or(Color::BLACK);
            let on = |v: Option<&str>| matches!(v, Some("1" | "true"));
            let weight = if on(attr("b")) { font_style::Weight::BOLD } else { font_style::Weight::NORMAL };
            let slant = if on(attr("i")) { font_style::Slant::Italic } else { font_style::Slant::Upright };
            let mut st = TextStyle::new();
            st.set_color(color).set_font_size(size).set_font_families(&[font, "Arial"]);
            st.set_font_style(FontStyle::new(weight, font_style::Width::NORMAL, slant));
            if attr("u").is_some_and(|u| u != "none") { st.set_decoration_type(TextDecoration::UNDERLINE); st.set_decoration_color(color); }
            if let Some(s) = child("lnSpc").and_then(|l| num(kid(l, "spcPct"), "val")) {
                st.set_height(s / 100000.0 * 1.17 * squeeze);
                st.set_height_override(true);
            }
            st
        };

        let mut ps = ParagraphStyle::new();
        ps.set_text_align(match attr("algn") { Some("ctr") => TextAlign::Center, Some("r") => TextAlign::Right, Some("just") => TextAlign::Justify, _ => TextAlign::Left });
        let mut b = ParagraphBuilder::new(&ps, fonts.clone());
        let mut first = None;
        for run in p.children() {
            let t = match run.tag_name().name() {
                "r" | "fld" => kid(run, "t").and_then(|t| t.text()).unwrap_or(""),
                "br" => "\n",
                _ => continue,
            };
            let st = run_style(kid(run, "rPr"));
            first.get_or_insert_with(|| st.clone());
            b.push_style(&st);
            b.add_text(t);
            b.pop();
        }
        let has_text = first.is_some();
        let base = first.unwrap_or_else(|| run_style(kid(p, "endParaRPr")));
        if !has_text { b.push_style(&base); b.add_text(" "); }
        let mut para = b.build();
        para.layout(if wrap { (right - left - margin).max(1.0) } else { 100000.0 });
        if !wrap { let w = para.max_intrinsic_width().ceil() + 1.0; para.layout(w); }

        let mark = levels.iter().find_map(|l| l.children().find(|n| matches!(n.tag_name().name(), "buNone" | "buChar" | "buAutoNum")));
        let label = match mark.filter(|_| has_text) {
            Some(m) if m.tag_name().name() == "buChar" => m.attribute("char").map(str::to_string),
            Some(m) if m.tag_name().name() == "buAutoNum" => {
                counters[level] += 1;
                let n = counters[level] + num(Some(m), "startAt").unwrap_or(1.0) as u32 - 1;
                let kind = m.attribute("type").unwrap_or("arabicPeriod");
                let letter = (b'a' + ((n - 1) % 26) as u8) as char;
                let s = if kind.starts_with("alphaLc") { letter.to_string() }
                    else if kind.starts_with("alphaUc") { letter.to_ascii_uppercase().to_string() }
                    else { n.to_string() };
                Some(if kind.ends_with("ParenR") { format!("{s})") } else { format!("{s}.") })
            }
            _ => { if has_text { counters[level] = 0; } None }
        };
        let bullet = label.map(|l| {
            let mut b = ParagraphBuilder::new(&ParagraphStyle::new(), fonts.clone());
            let mut st = base.clone();
            if let Some(color) = child("buClr").and_then(|f| theme.color(f)) { st.set_color(color); }
            if let Some(p) = num(child("buSzPct"), "val") { st.set_font_size(base.font_size() * p / 100000.0); }
            if let Some(p) = num(child("buSzPts"), "val") { st.set_font_size(p / 100.0 * shrink); }
            if let Some(f) = child("buFont").and_then(|f| f.attribute("typeface")) { st.set_font_families(&[f, "Arial"]); }
            b.push_style(&st);
            b.add_text(l);
            let mut p = b.build();
            p.layout(200.0);
            p
        });
        let before = child("spcBef").and_then(|s| num(kid(s, "spcPts"), "val")).unwrap_or(0.0) / 100.0;
        let after = child("spcAft").and_then(|s| num(kid(s, "spcPts"), "val")).unwrap_or(0.0) / 100.0;
        total += before + para.height() + after;
        blocks.push((before, margin, indent, bullet, para, after));
    }
    if !auto || total <= bottom - top || shrink <= 0.4 { break (blocks, total); }
    shrink -= 0.05;
    };
    let mut y = match body_attr("anchor") {
        Some("ctr") => top + (bottom - top - total) / 2.0,
        Some("b") => bottom - total,
        _ => top,
    };
    for (i, (before, margin, indent, bullet, para, after)) in blocks.into_iter().enumerate() {
        y += before;
        let look = ctx.view.anim.look(id, Some(i), ctx.view.step, ctx.view.t, ctx.deck.size);
        let count = animate(c, &look, Rect::from_ltrb(left, y, right, y + para.height()));
        if look.alpha > 0.0 {
        if let Some(b) = bullet { b.paint(c, (left + margin + indent, y)); }
        para.paint(c, (left + margin, y));
        }
        c.restore_to_count(count);
        y += para.height() + after;
    }
}

/// Things in the deck this version cannot play, so the presenter is warned.
pub fn warnings(deck: &Deck) -> String {
    let checks = [("presetClass=\"emph\"", "emphasis effects"), ("<p:animMotion", "motion paths"), ("r:link=", "linked media"),
        ("<a:tbl>", "tables"), ("<c:chart", "charts"), ("<dgm:", "SmartArt")];
    let found: Vec<_> = checks.iter().filter(|(tag, _)| deck.slides.iter().any(|s| deck.text(s).contains(tag))).map(|c| c.1).collect();
    if found.is_empty() { String::new() } else { format!("Not supported yet: {}", found.join(", ")) }
}
