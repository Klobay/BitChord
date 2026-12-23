//! Puts the app inside the installer: `pack <program> <app folder> <version> <setup.exe>`.

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [program, app, version, setup] = arguments.as_slice() else {
        eprintln!("usage: pack <program> <app folder> <version> <setup.exe>");
        std::process::exit(2);
    };
    let app = std::path::Path::new(app);
    if !app.join("BitChord.exe").is_file() {
        eprintln!("{} has no BitChord.exe in it", app.display());
        std::process::exit(1);
    }
    match bitchord_setup::payload::pack(program.as_ref(), app, version, setup.as_ref(), 12) {
        Ok(p) => println!("{setup}: BitChord {}, {} MB unpacked", p.version, p.size / 1_000_000),
        Err(e) => {
            let _ = std::fs::remove_file(setup);
            eprintln!("could not pack {}: {e}", app.display());
            std::process::exit(1);
        }
    }
}
