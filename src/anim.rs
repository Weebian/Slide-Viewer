//! Click-by-click animation order, read from a slide's timing tree.
use roxmltree::{Document, Node};

pub struct Fx { pub shape: String, pub class: String, preset: u32, sub: u32, delay: f32, dur: f32, para: Option<(usize, usize)> }
#[derive(Default)]
pub struct Anim { pub steps: Vec<Vec<Fx>>, pub auto: bool, pub fade_in: bool }

/// What to draw for a shape or paragraph: opacity, offset in points, zoom, revealed part and edge.
pub struct Look { pub alpha: f32, pub dx: f32, pub dy: f32, pub zoom: f32, pub wipe: f32, pub from: u32 }

fn secs(v: Option<&str>) -> f32 { v.and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 1000.0 }
fn kids<'a>(n: Node<'a, 'a>, name: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    n.children().filter(move |c| c.tag_name().name() == name)
}

impl Anim {
    pub fn parse(xml: &str) -> Anim {
        let mut a = Anim::default();
        let Ok(doc) = Document::parse(xml) else { return a };
        a.fade_in = doc.descendants().any(|n| n.tag_name().name() == "transition");
        let Some(main) = doc.descendants().find(|n| n.attribute("nodeType") == Some("mainSeq")) else { return a };
        for (i, click) in kids(main, "childTnLst").flat_map(|l| kids(l, "par")).enumerate() {
            let mut step = vec![];
            for e in click.descendants().filter(|n| n.attribute("presetClass").is_some()) {
                if i == 0 { a.auto = e.attribute("nodeType") != Some("clickEffect") && (a.auto || step.is_empty()); }
                // Delays add up from the click down to the effect.
                let delay = e.ancestors().take_while(|n| *n != main).filter(|n| n.tag_name().name() == "cTn")
                    .flat_map(|n| kids(n, "stCondLst").flat_map(|l| kids(l, "cond")))
                    .map(|c| secs(c.attribute("delay"))).sum();
                let dur = e.descendants().filter(|n| *n != e).map(|n| secs(n.attribute("dur"))).fold(0.0, f32::max);
                let find = |t: &str| e.descendants().find(|n| n.tag_name().name() == t);
                let Some(shape) = find("spTgt").and_then(|n| n.attribute("spid")) else { continue };
                let int = |v: Option<&str>| v.and_then(|v| v.parse().ok()).unwrap_or(0);
                step.push(Fx {
                    shape: shape.into(), class: e.attribute("presetClass").unwrap_or("").into(),
                    preset: int(e.attribute("presetID")), sub: int(e.attribute("presetSubtype")), delay, dur,
                    para: find("pRg").map(|r| (int(r.attribute("st")) as usize, int(r.attribute("end")) as usize)),
                });
            }
            a.steps.push(step);
        }
        a
    }

    pub fn length(&self, step: usize) -> f32 {
        let s = step.checked_sub(1).and_then(|i| self.steps.get(i));
        s.map_or(0.0, |s| s.iter().map(|f| f.delay + f.dur).fold(0.0, f32::max)).max(if step == 0 && self.fade_in { 0.5 } else { 0.0 })
    }

    /// `step` clicks have happened, the latest `t` seconds ago.
    pub fn look(&self, shape: &str, para: Option<usize>, step: usize, t: f32, slide: (f32, f32)) -> Look {
        let mine = |f: &&Fx| f.shape == shape && matches!(f.class.as_str(), "entr" | "exit") && match (f.para, para) {
            (None, None) => true,
            (Some((a, b)), Some(p)) => p >= a && p <= b,
            _ => false,
        };
        let mut look = Look { alpha: 1.0, dx: 0.0, dy: 0.0, zoom: 1.0, wipe: 1.0, from: 0 };
        if self.steps.iter().flatten().find(mine).is_some_and(|f| f.class == "entr") { look.alpha = 0.0; }
        for (k, s) in self.steps.iter().enumerate().take(step) {
            for f in s.iter().filter(mine) {
                let p = if k + 1 < step { 1.0 } else if t < f.delay { 0.0 } else { ((t - f.delay) / f.dur.max(0.001)).min(1.0) };
                let started = k + 1 < step || t >= f.delay;
                let v = if f.class == "entr" { p } else { 1.0 - p };
                look = Look { alpha: v, dx: 0.0, dy: 0.0, zoom: 1.0, wipe: 1.0, from: f.sub };
                if f.preset == 1 || matches!(f.preset, 2 | 22 | 23 | 53) {
                    look.alpha = if f.class == "entr" { if started { 1.0 } else { 0.0 } } else if p < 1.0 { 1.0 } else { 0.0 };
                }
                match f.preset {
                    2 => {
                        look.dx = (1.0 - v) * slide.0 * if f.sub & 8 != 0 { -1.0 } else if f.sub & 2 != 0 { 1.0 } else { 0.0 };
                        look.dy = (1.0 - v) * slide.1 * if f.sub & 1 != 0 { -1.0 } else if f.sub & 4 != 0 { 1.0 } else { 0.0 };
                    }
                    22 => look.wipe = v,
                    23 | 53 => look.zoom = v,
                    _ => {}
                }
            }
        }
        look
    }
}
