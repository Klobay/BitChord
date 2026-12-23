//! Draws every screen to a folder of pictures: `cargo run --bin pictures -- <folder>`.

fn main() {
    let folder = std::env::args().nth(1).unwrap();
    pictures(std::path::Path::new(&folder));
}

fn pictures(into: &std::path::Path) {
    use bitchord_setup::ui::{Job, Page, Ui, HEIGHT, WIDTH};
    let scale = 2.0;
    let mut to = tiny_skia::Pixmap::new((WIDTH * scale) as u32, (HEIGHT * scale) as u32).unwrap();
    let failed = Page::Failed { title: "Not enough space".into(), body: "BitChord needs 512 MB on drive C.".into(), again: true };
    let shots = [
        ("install", Job::Install, Page::Ready, 0.0),
        ("working", Job::Install, Page::Working, 0.43),
        ("done", Job::Install, Page::Done, 0.0),
        ("update", Job::Update, Page::Ready, 0.0),
        ("open", Job::Update, Page::Open, 0.0),
        ("failed", Job::Install, failed, 0.0),
        ("uninstall", Job::Uninstall, Page::Ready, 0.0),
        ("removing", Job::Uninstall, Page::Working, 0.3),
        ("removed", Job::Uninstall, Page::Done, 0.0),
    ];
    for (n, (name, job, page, progress)) in shots.into_iter().enumerate() {
        let mut ui = Ui::new(job, "1.11.1".into(), 512_000_000, r"C:\Users\Alex\AppData\Local\Programs\BitChord".into());
        ui.tick(0.6 + n as f32 * 1.9);
        if page != Page::Ready { ui.show(page); }
        ui.progress = progress;
        for _ in 0..90 { ui.tick(1.0 / 60.0); ui.draw(&mut to, 0.1); }
        let from = std::time::Instant::now();
        ui.draw(&mut to, scale);
        println!("{name} {:?}", from.elapsed());
        to.save_png(into.join(format!("{name}.png"))).unwrap();
    }
}
