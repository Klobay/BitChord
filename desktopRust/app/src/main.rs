#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod desk;
mod accounts;
mod art;
mod asks;
mod bars;
mod browsers;
mod carry;
mod cfg;
mod chrome;
mod clips;
mod detail;
mod downloads;
mod drawer;
mod history;
mod home;
mod icons;
mod library;
mod linked;
mod lists;
mod local;
mod looks;
mod lyrics;
mod menus;
mod mixview;
mod mesh;
mod motion;
mod narrow;
mod net;
mod now;
mod parts;
mod party;
mod phones;
mod player;
mod prompts;
mod queue_panel;
mod reorder;
mod replay;
mod scrobble;
mod search;
mod settings;
mod sources;
mod spotify;
mod shell;
mod tall;
mod state;
mod strings;
mod swept;
mod tasks;
mod trouble;

use kit::*;
use std::rc::Rc;
use std::sync::Arc;

/// The letters come inside the program, so they are never waited for nor copied.
fn font(name: &str) -> Option<&'static [u8]> {
    macro_rules! file { ($f:literal) => { include_bytes!(concat!("../../../app/src/main/res/font/", $f)) } }
    Some(match name {
        "sf_pro_display_bold" => file!("sf_pro_display_bold.otf"),
        "sf_pro_display_heavy" => file!("sf_pro_display_heavy.otf"),
        "sf_pro_display_medium" => file!("sf_pro_display_medium.otf"),
        "sf_pro_display_regular" => file!("sf_pro_display_regular.otf"),
        "sf_pro_display_semibold" => file!("sf_pro_display_semibold.otf"),
        "vazirmatn_bold" => file!("vazirmatn_bold.ttf"),
        "vazirmatn_extrabold" => file!("vazirmatn_extrabold.ttf"),
        "vazirmatn_medium" => file!("vazirmatn_medium.ttf"),
        "vazirmatn_regular" => file!("vazirmatn_regular.ttf"),
        "vazirmatn_semibold" => file!("vazirmatn_semibold.ttf"),
        _ => return None,
    })
}
/// The browser page that writes slips for songs only the account may have.
struct Page(host::page::Page);
impl bcore::pot::Page for Page {
    fn run(&mut self, script: &str) -> Result<(), String> { self.0.run(script) }
    fn hear(&mut self, within: std::time::Duration) -> Result<String, String> { self.0.hear(within) }
}
fn main() {
    if host::web::main() || host::page::main() { return }
    let again = std::env::args().any(|a| a == trouble::AGAIN);
    // One that takes over from a broken one gives it a moment to go.
    for _ in 0..50 { if !again || !host::desk::there() { break } std::thread::sleep(std::time::Duration::from_millis(100)) }
    if !host::desk::first() { return }
    trouble::watch();
    carry::over();
    cfg::load();
    accounts::begin();
    bcore::cipher::keep_in(cfg::dir().join("cache").join("web player"));
    bcore::pot::pages(|| Ok(Box::new(Page(host::page::Page::open(bcore::http::CHROME)?))));
    shaders::keep_in(cfg::dir().join("cache").join("shaders"));
    strings::choose(&cfg::text("app_language", ""));
    let started = std::time::Instant::now();
    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(Setup {
        title: "BitChord".into(), size: (1280.0, 820.0), least: (420.0, 560.0), place: cfg::json("window_place"), maximized: cfg::is("window_maximized", "true"),
        frameless: true, icon: None, background: if cfg::is("theme_mode", "LIGHT") { WHITE } else { BLACK }, hidden: std::env::args().any(|a| a == "--hidden"),
    }, Rc::new(font), |w| Images::new(Arc::new(net::picture), w, 4), |ui, w| shell::Shell::new(ui, w))));
    if went.is_err() { trouble::start_again(started.elapsed()) }
}
