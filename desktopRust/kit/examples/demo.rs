//! A page that uses most of the toolkit, for looking at.
use kit::*;
use std::sync::Arc;
struct Demo { on: bool, tab: usize, edit: Var<Edit>, list: Var<ListState>, row: Var<ListState> }
impl App for Demo {
    fn wake(&mut self, _: &mut Ui) -> bool { false }
    fn ui(&mut self, ui: &mut Ui) {
        if ui.win.close_asked { ui.win.cmd(Cmd::Quit) }
        let t = ui.theme;
        ui.stack(m().fill().bg(t.background), Al::TL, |ui| {
            let list = self.list.clone();
            ui.list(m().fill(), &list, col().pad(70.0, 40.0).gap(10.0), |ui, l| {
                l.item(ui, "title", |ui| { ui.text(m().pad2(20.0, 6.0), "Listen Now", t.t.display_large.c(t.on_background)); });
                l.item(ui, "row", |ui| {
                    let row = self.row.clone();
                    ui.list(m().fill_w(), &row, kit::row().pad(20.0, 20.0).gap(14.0), |ui, l| {
                        l.items(ui, 20, |i| i, |ui, i| {
                            let c = ui.click();
                            ui.col(m().w(160.0).tap(&c), Arr::Gap(6.0), START, |ui| {
                                let h = i as f32 / 20.0;
                                ui.space(m().size(160.0).clip(smooth(14.0)).bg(vertical(&[rgb(0xFA2D48).mix(rgb(0x2D48FA), h), rgb(0x101020)])));
                                ui.text(m(), format!("Album number {i} with a long name"), t.t.body_medium.one().c(t.on_surface));
                            });
                        });
                    });
                });
                l.item(ui, "field", |ui| {
                    let edit = self.edit.clone();
                    ui.stack(m().pad2(20.0, 0.0).w(400.0).h(40.0).bg_in(t.surface_variant, SQUIRCLE).pad2(14.0, 0.0), Al::CL, |ui| {
                        ui.field(m().fill_w(), &edit, "Search", FieldLook { text: t.t.body_large.c(t.on_surface), hint: t.on_surface_variant, caret: ACCENT_RED, select: ACCENT_RED.a(0.4), password: false, multi: false });
                    });
                });
                l.item(ui, "swap", |ui| {
                    let tab = self.tab;
                    ui.swap(tab, m().pad2(20.0, 0.0), Al::TL, |_, _| (Tr::fade(tween(200.0)).and_slide_px(60.0, 0.0, tween(380.0)), Tr::fade(tween(120.0))), |ui, v| {
                        ui.text(m(), format!("Page {v} — سلام 日本語 😀"), t.t.headline_medium.c(t.on_surface));
                    });
                });
                l.items(ui, 500, |i| i, |ui, i| {
                    let c = ui.click();
                    if c.clicked { self.tab = i; self.on = !self.on }
                    ui.row(m().fill_w().pad2(12.0, 0.0).h(56.0).tap(&c).pad2(8.0, 0.0), Arr::Gap(12.0), MID, |ui| {
                        ui.space(m().size(44.0).clip(r(7.0)).bg(t.surface_variant));
                        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                            ui.text(m(), format!("Song {i}"), t.t.title_medium.one().c(t.on_surface));
                            ui.text(m(), "Artist", t.t.body_medium.one().c(t.on_surface_variant));
                        });
                        ui.text(m(), "3:4", t.t.label_medium.c(t.on_surface_variant));
                    });
                });
            });
            ui.row(m().fill_w().h(56.0).frost(Frost::new(28.0, t.background.a(0.5), 0.08)).block().pad2(16.0, 0.0), Arr::Center, MID, |ui| {
                for i in 0..4 {
                    let c = ui.click();
                    if c.clicked { self.tab = i }
                    let a = ui.anim(if self.tab == i { 1.0 } else { 0.0 }, spring(0.82, 420.0));
                    ui.text(m().tap(&c).clip(r(9.0)).bg(WHITE.a(0.12 * a)).pad2(14.0, 8.0), format!("Tab {i}"), t.t.title_medium.c(t.on_surface));
                }
            });
            ui.visible(self.on, m().at(Al::BC).pad(20.0), Tr::fade(tween(200.0)).and_scale(0.8, spring(0.7, 400.0)), Tr::fade(tween(200.0)), |ui| {
                ui.text(m().bg_in(t.surface_variant, CIRCLE).pad2(20.0, 12.0), "Hello there", t.t.body_large.c(WHITE));
            });
        });
        if std::env::var("FRAMES").is_ok() { eprintln!("frame {:.3} busy {}", ui.now, ui.busy) }
    }
}
const SQUIRCLE: Shape = Shape::SquirclePill;
fn main() {
    let fonts = |n: &str| std::fs::read(format!("../app/src/main/res/font/{n}.ttf")).or_else(|_| std::fs::read(format!("../app/src/main/res/font/{n}.otf"))).ok().map(|b| &*Vec::leak(b));
    run(Setup { title: "Demo".into(), size: (1100.0, 760.0), least: (400.0, 300.0), place: None, maximized: false, frameless: false, icon: None, background: BLACK, hidden: false },
        std::rc::Rc::new(fonts), |w| Images::new(Arc::new(|_| None), w, 2),
        |_, _| Demo { on: false, tab: 0, edit: Var::new(Edit::default()), list: Var::new(Default::default()), row: Var::new(Default::default()) });
}
