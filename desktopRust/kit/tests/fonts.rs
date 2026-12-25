//! The system's fonts are got ready to the side while texts are laid out.
use kit::*;
use std::rc::Rc;

#[test]
fn fonts_are_warmed_up_while_in_use() {
    static LETTERS: &[u8] = include_bytes!("../../../app/src/main/res/font/sf_pro_display_regular.otf");
    let mut f = Fonts::new(Rc::new(|_| Some(LETTERS)));
    f.warm_up();
    let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    let mut n = 0;
    while std::time::Instant::now() < until {
        for text in ["日本語 中文", "🎧❤️", "العربية", "Words", "हिन्दी"] {
            n += 1;
            assert!(f.lay(&[(&format!("{text} {n}"), TS::new(15.0, 400, 0.0))], 0.0, 1000.0, 1.0).w > 0.0);
        }
        if n % 500 == 0 { f.forget() }
    }
}
