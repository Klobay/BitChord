//! What moves is looked at picture by picture, as it would be on the screen.
use kit::*;
use std::cell::Cell;
use std::rc::Rc;

const W: i32 = 400;
const H: i32 = 500;
const FRAME: f64 = 1.0 / 60.0;
/// One at a time, as in the app: fonts are the system's, and not all of them take being used from several threads.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
fn ui() -> Ui {
    static LETTERS: &[u8] = include_bytes!("../../../app/src/main/res/font/sf_pro_display_regular.otf");
    Ui::new(Fonts::new(Rc::new(|_| Some(LETTERS))), Images::none())
}
/// How bright each pixel is.
struct Seen(Vec<u8>);
impl Seen {
    fn at(&self, x: i32, y: i32) -> f64 { self.0[((y * W + x) * 4) as usize] as f64 }
    /// The middle of all the light between two heights.
    fn middle(&self, top: i32, bottom: i32) -> f64 {
        let (mut sum, mut all) = (0.0, 0.0);
        for y in top..bottom { for x in 0..W { let v = self.at(x, y); sum += v * (y as f64 + 0.5); all += v } }
        sum / all
    }
}
fn show(ui: &mut Ui, n: usize, f: &mut dyn FnMut(&mut Ui)) -> Seen {
    ui.frame(1.0 + n as f64 * FRAME, W as f32, H as f32, 1.0, f);
    let info = sk::ImageInfo::new((W, H), sk::ColorType::RGBA8888, sk::AlphaType::Premul, None);
    let mut s = sk::surfaces::raster(&info, None, None).unwrap();
    s.canvas().clear(BLACK);
    ui.paint(s.canvas());
    let mut out = vec![0; (W * H * 4) as usize];
    assert!(s.read_pixels(&info, &mut out, W as usize * 4, (0, 0)));
    Seen(out)
}
const LINE: TS = TS::new(15.0, 400, 0.0);

#[test]
fn words_grow_without_trembling() {
    let _alone = alone();
    let mut ui = ui();
    let on = Cell::new(false);
    let mut page = |ui: &mut Ui| {
        let s = ui.anim(if on.get() { 1.06 } else { 1.0 }, tween_with(400.0, Ease::Linear));
        ui.stack(m().size2(300.0, 400.0).scale(s), Al::TL, |ui| {
            ui.text(m().pad4(20.0, 40.0, 0.0, 0.0), "A line of words", LINE);
            ui.text(m().pad4(20.0, 330.0, 0.0, 0.0), "Another line of them", LINE);
        });
    };
    show(&mut ui, 0, &mut page);
    show(&mut ui, 1, &mut page);
    on.set(true);
    // Each line goes the same way at the same pace: up here, down there.
    let all: Vec<Seen> = (2..27).map(|n| show(&mut ui, n, &mut page)).collect();
    for (top, bottom, way) in [(20, 80, -1.0), (300, 380, 1.0)] {
        let at: Vec<f64> = all.iter().map(|s| s.middle(top, bottom)).collect();
        let steps: Vec<f64> = at.windows(2).map(|w| (w[1] - w[0]) * way).collect();
        let moving = &steps[2..22];
        let mean = moving.iter().sum::<f64>() / moving.len() as f64;
        assert!(mean > 0.2, "{mean}");
        for s in moving { assert!((s - mean).abs() < 0.12, "{steps:.2?}") }
    }
    // At rest it is as sharp as if it had always been that size.
    let last = show(&mut ui, 40, &mut page);
    let last = if ui.busy { show(&mut ui, 41, &mut page) } else { last };
    assert!(!ui.busy);
    let mut other = self::ui();
    show(&mut other, 0, &mut page);
    assert!(show(&mut other, 1, &mut page).0 == last.0);
}
#[test]
fn what_slides_moves_as_one() {
    let _alone = alone();
    let mut ui = ui();
    let y = Cell::new(0.0);
    let mut page = |ui: &mut Ui| {
        let y = y.get();
        ui.stack(m().layer(Layer::shift(0.0, y)).size2(300.0, 100.0), Al::TL, |ui| {
            ui.space(m().offset_px(20.0, 20.0).size2(100.0, 30.0).bg(WHITE));
            ui.text(m().offset_px(140.0, 20.0), "Words", LINE);
        });
    };
    let first = show(&mut ui, 0, &mut page);
    for n in 1..60 {
        y.set(n as f32 * 0.37);
        let now = show(&mut ui, n, &mut page);
        let by = y.get().round() as i32;
        for y in 0..100 { for x in 0..W { assert_eq!(first.at(x, y), now.at(x, y + by), "{x} {y} moved by {by}") } }
    }
}
#[test]
fn a_list_follows_the_wheel_evenly() {
    let _alone = alone();
    let mut ui = ui();
    let state: Rc<Cell<Option<Var<ListState>>>> = Default::default();
    let mut page = |ui: &mut Ui| {
        let s = ui.list_state();
        state.set(Some(Var(s.0.clone())));
        ui.list(m().fill(), &s, col(), |ui, l| l.items(ui, 200, |i| i, |ui, i| { ui.text(m().pad2(10.0, 3.3), format!("Song {i}"), LINE); }));
    };
    let places = || { let s = state.take().unwrap(); let v: Vec<(usize, f32)> = s.with(|l| l.shown.iter().map(|i| (i.0, i.1)).collect()); v };
    ui.push(Event::Move(100.0, 100.0));
    for n in 0..5 { show(&mut ui, n, &mut page); }
    let mut last = places();
    let mut steps = vec![];
    // Three notches of the wheel, a little apart.
    for n in 5..60 {
        if [5, 9, 13].contains(&n) { ui.push(Event::Wheel(0.0, 1.0, false)) }
        show(&mut ui, n, &mut page);
        let now = places();
        let moved: Vec<f32> = now.iter().filter_map(|(i, y)| last.iter().find(|l| l.0 == *i).map(|l| l.1 - y)).collect();
        assert!(moved.iter().all(|m| *m == moved[0] && m.fract() == 0.0), "{moved:?}");
        steps.push(moved[0]);
        last = now;
    }
    let notch = H as f32 * 0.15;
    assert_eq!(steps.iter().sum::<f32>(), 3.0 * notch);
    assert!(steps[0] > 0.0 && *steps.last().unwrap() == 0.0, "{steps:?}");
    // No jolts: its speed never changes by more than a part of what one notch is.
    assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() <= notch * 0.12), "{steps:?}");
    assert!(!ui.busy);
}
#[test]
fn a_mouse_over_nothing_draws_nothing() {
    let _alone = alone();
    let mut ui = ui();
    let mut page = |ui: &mut Ui| {
        let c = ui.click();
        ui.space(m().offset_px(100.0, 100.0).tap(&c).size(50.0));
    };
    ui.push(Event::Move(10.0, 10.0));
    for n in 0..3 { show(&mut ui, n, &mut page); }
    assert!(ui.passes((20.0, 30.0)));
    assert!(!ui.passes((120.0, 120.0)));
}
