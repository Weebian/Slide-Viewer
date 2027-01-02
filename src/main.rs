#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod anim;
mod deck;
mod media;
mod render;
use deck::{Deck, Res};
use slint::winit_030::{winit::window::Fullscreen, WinitWindowAccessor};
use std::{cell::RefCell, rc::Rc, time::{Duration, Instant}};

slint::slint! {
    import { Button, HorizontalBox, VerticalBox } from "std-widgets.slint";
    export component Presenter inherits Window {
        title: "Slide Player"; preferred-width: 1000px; preferred-height: 560px;
        in property <image> current; in property <image> next;
        in property <string> status: "Open a presentation to begin."; in property <string> note;
        callback command(string);
        forward-focus: keys;
        keys := FocusScope {
            key-pressed(e) => {
                if e.text == Key.RightArrow || e.text == " " || e.text == Key.PageDown { root.command("next"); }
                if e.text == Key.LeftArrow || e.text == Key.PageUp { root.command("prev"); }
                if e.text == Key.F5 { root.command("start"); }
                if e.text == Key.Escape { root.command("end"); }
                if e.text == "b" { root.command("black"); }
                if e.text == "p" { root.command("media"); }
                accept
            }
            VerticalBox {
                HorizontalBox {
                    Image { source: root.current; image-fit: contain; horizontal-stretch: 3; min-width: 300px; }
                    Image { source: root.next; image-fit: contain; horizontal-stretch: 1; min-width: 150px; }
                }
                Text { text: root.status; }
                Text { text: root.note; wrap: word-wrap; }
                HorizontalBox {
                    Button { text: "Open"; clicked => { root.command("open"); keys.focus(); } }
                    Button { text: "Previous"; clicked => { root.command("prev"); keys.focus(); } }
                    Button { text: "Next"; clicked => { root.command("next"); keys.focus(); } }
                    Button { text: "Change screen"; clicked => { root.command("screen"); keys.focus(); } }
                    Button { text: "Start (F5)"; clicked => { root.command("start"); } }
                    Button { text: "Black (B)"; clicked => { root.command("black"); keys.focus(); } }
                    Button { text: "End (Esc)"; clicked => { root.command("end"); keys.focus(); } }
                }
            }
        }
    }
    export component Audience inherits Window {
        title: "Audience"; background: black;
        in property <image> current; in property <bool> blank; in property <float> shade: 1;
        callback command(string);
        forward-focus: keys;
        keys := FocusScope {
            key-pressed(e) => {
                if e.text == Key.RightArrow || e.text == " " || e.text == Key.PageDown { root.command("next"); }
                if e.text == Key.LeftArrow || e.text == Key.PageUp { root.command("prev"); }
                if e.text == Key.Escape { root.command("end"); }
                if e.text == "b" { root.command("black"); }
                if e.text == "p" { root.command("media"); }
                accept
            }
            if !root.blank: Image { opacity: root.shade; source: root.current; image-fit: contain; width: 100%; height: 100%; }
            TouchArea { clicked => { root.command("next"); keys.focus(); } }
        }
    }
}

struct State { deck: Option<Deck>, index: usize, screen: usize, cache: render::Cache, since: Instant, started: Option<Instant>, anim: anim::Anim, step: usize, moving: bool, shown: Instant, playing: Vec<media::Player> }

impl State {
    fn draw(&mut self, p: &Presenter, a: &Audience) {
        let Some(deck) = &self.deck else { return };
        let img = render::render(deck, self.index, 1920, &mut self.cache, &render::View { anim: &self.anim, step: self.step, t: self.since.elapsed().as_secs_f32() });
        a.set_shade(if self.anim.fade_in && self.step == 0 { (self.since.elapsed().as_secs_f32() / 0.5).min(1.0) } else { 1.0 });
        p.set_current(img.clone());
        a.set_current(img);
    }
    fn go(&mut self, index: usize, p: &Presenter, a: &Audience) {
        let Some(deck) = &self.deck else { return };
        self.index = index.min(deck.slides.len() - 1);
        self.cache = Default::default();
        self.playing.clear();
        self.shown = Instant::now();
        self.anim = anim::Anim::parse(deck.text(&deck.slides[self.index]));
        self.step = 0;
        self.moving = true;
        self.since = Instant::now();
        let next = if self.index + 1 < deck.slides.len() {
            render::render(deck, self.index + 1, 480, &mut Default::default(), &render::View { anim: &Default::default(), step: 0, t: 0.0 })
        } else { Default::default() };
        p.set_next(next);
        self.draw(p, a);
        if self.anim.auto { self.advance(p, a); }
    }
    /// One click: the next animation step, or the next slide.
    fn advance(&mut self, p: &Presenter, a: &Audience) {
        let Some(deck) = &self.deck else { return };
        if self.step < self.anim.steps.len() {
            self.step += 1;
            self.since = Instant::now();
            self.moving = true;
            let starts: Vec<String> = self.anim.steps[self.step - 1].iter().filter(|f| f.class == "mediacall").map(|f| f.shape.clone()).collect();
            self.play(a, Some(&starts));
            self.draw(p, a);
        } else if self.index + 1 < deck.slides.len() {
            self.go(self.index + 1, p, a);
        }
    }
    /// Plays the slide's media on the audience screen; None plays all of it.
    fn play(&mut self, a: &Audience, only: Option<&[String]>) {
        let Some(deck) = &self.deck else { return };
        if self.started.is_none() { return; }
        let size = a.window().size();
        let scale = (size.width as f32 / deck.size.0).min(size.height as f32 / deck.size.1);
        let (ox, oy) = ((size.width as f32 - deck.size.0 * scale) / 2.0, (size.height as f32 - deck.size.1 * scale) / 2.0);
        let mut owner = 0isize;
        a.window().with_winit_window(|w| {
            use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) { owner = h.hwnd.get(); }
        });
        for (id, part, area) in render::media(deck, self.index) {
            if only.is_some_and(|o| !o.contains(&id)) { continue; }
            let name = part.rsplit('/').next().unwrap_or("media");
            let file = std::env::temp_dir().join(format!("slideplayer-{}-{name}", std::process::id()));
            if !file.exists() && std::fs::write(&file, &deck.parts[&part]).is_err() { continue; }
            let area = area.map(|[x, y, w, h]| [(ox + x * scale) as i32, (oy + y * scale) as i32, (w * scale) as i32, (h * scale) as i32]);
            self.playing.extend(media::play(&file, owner, area));
        }
    }
    fn open(&mut self, path: &str, p: &Presenter, a: &Audience) {
        match Deck::open(path) {
            Ok(d) => {
                p.set_note(render::warnings(&d).into());
                self.deck = Some(d);
                self.go(0, p, a);
            }
            Err(e) => p.set_note(format!("Could not open the file: {e}").into()),
        }
    }
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // player --png <deck> <folder> writes every slide as a picture, for checking.
    if args.first().is_some_and(|a| a == "--png") && args.len() == 3 {
        let d = Deck::open(&args[1])?;
        for i in 0..d.slides.len() {
            let img = render::render(&d, i, 960, &mut Default::default(), &render::View { anim: &Default::default(), step: 0, t: 0.0 }).to_rgba8().ok_or("no pixels")?;
            let info = skia_safe::ImageInfo::new((img.width() as i32, img.height() as i32), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None);
            let bytes: Vec<u8> = img.as_slice().iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect();
            let sk = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&bytes), img.width() as usize * 4).ok_or("image")?;
            let png = sk.encode(None, skia_safe::EncodedImageFormat::PNG, 100).ok_or("png")?;
            std::fs::write(format!("{}/{:02}.png", args[2], i + 1), png.as_bytes())?;
        }
        return Ok(());
    }

    let presenter = Presenter::new()?;
    let audience = Audience::new()?;
    let state = Rc::new(RefCell::new(State { deck: None, index: 0, screen: 1, cache: Default::default(), since: Instant::now(), started: None, anim: Default::default(), step: 0, moving: false, shown: Instant::now(), playing: vec![] }));

    let run = {
        let (s, p, a) = (state.clone(), presenter.as_weak(), audience.as_weak());
        Rc::new(move |cmd: slint::SharedString| {
            let (p, a) = (p.unwrap(), a.unwrap());
            if cmd == "open" {
                let file = rfd::FileDialog::new().add_filter("PowerPoint", &["pptx", "ppsx"]).pick_file();
                if let Some(f) = file { s.borrow_mut().open(&f.to_string_lossy(), &p, &a); }
                return;
            }
            let mut st = s.borrow_mut();
            match cmd.as_str() {
                "next" => st.advance(&p, &a),
                "media" => { st.playing.clear(); st.play(&a, None); }
                "prev" => { let i = st.index.saturating_sub(1); st.go(i, &p, &a); }
                "black" => { st.playing.clear(); a.set_blank(!a.get_blank()) }
                "end" => { st.playing.clear(); let _ = a.hide(); st.started = None; }
                "screen" => p.window().with_winit_window(|w| {
                    let n = w.available_monitors().count().max(1);
                    st.screen = (st.screen + 1) % n;
                    p.set_note(format!("Show will use screen {} of {n}", st.screen + 1).into());
                }).unwrap_or_default(),
                "start" if st.deck.is_some() => {
                    if a.show().is_err() { return; }
                    a.set_blank(false);
                    st.started = Some(Instant::now());
                    let (weak, screen) = (a.as_weak(), st.screen);
                    slint::Timer::single_shot(Duration::from_millis(100), move || {
                        weak.unwrap().window().with_winit_window(|w| {
                            let list: Vec<_> = w.available_monitors().collect();
                            w.set_fullscreen(Some(Fullscreen::Borderless(list.get(screen).or(list.first()).cloned())));
                        });
                    });
                }
                _ => {}
            }
        })
    };
    let r = run.clone();
    presenter.on_command(move |c| r(c));
    audience.on_command(move |c| run(c));

    if let Some(path) = args.first() { state.borrow_mut().open(path, &presenter, &audience); }

    let timer = slint::Timer::default();
    let (s, p, a) = (state, presenter.as_weak(), audience.as_weak());
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(20), move || {
        let (Ok(mut st), Some(p), Some(a)) = (s.try_borrow_mut(), p.upgrade(), a.upgrade()) else { return };
        let elapsed = st.since.elapsed();
        let moving = st.moving;
        st.moving = moving && elapsed.as_secs_f32() < st.anim.length(st.step) + 0.05;
        let alive = st.shown.elapsed();
        if st.cache.tick(alive) || moving { st.draw(&p, &a); }
        if let Some(d) = &st.deck {
            let t = st.started.map_or(0, |t| t.elapsed().as_secs());
            p.set_status(format!("Slide {} of {}    {:02}:{:02}", st.index + 1, d.slides.len(), t / 60, t % 60).into());
        }
    });
    presenter.run()?;
    Ok(())
}
