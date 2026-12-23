//! Colours and text styles, as the phone app's theme has them.
use crate::geom::*;
use crate::text::{Family, TS};

pub const ACCENT_RED: Color = rgb(0xFA2D48);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Font {
    #[default]
    Default,
    Legacy,
    Persian,
}
#[derive(Clone, Copy)]
pub struct Type {
    pub display_large: TS,
    pub display_medium: TS,
    pub display_small: TS,
    pub headline_large: TS,
    pub headline_medium: TS,
    pub headline_small: TS,
    pub title_large: TS,
    pub title_medium: TS,
    pub title_small: TS,
    pub body_large: TS,
    pub body_medium: TS,
    pub body_small: TS,
    pub label_large: TS,
    pub label_medium: TS,
    pub label_small: TS,
}
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub primary: Color,
    pub on_primary: Color,
    pub background: Color,
    pub on_background: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub surface_variant: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub error: Color,
    pub font: Font,
    pub t: Type,
}
impl Theme {
    pub fn dark() -> Theme {
        Theme {
            dark: true, primary: WHITE, on_primary: BLACK, background: BLACK, on_background: WHITE, surface: rgb(0x0D0D0F),
            on_surface: WHITE, surface_variant: rgb(0x1C1C1E), on_surface_variant: rgb(0x8E8E93), outline: rgb(0x2C2C2E),
            error: rgb(0xF2B8B5), font: Font::Default, t: Type::of(Font::Default),
        }
    }
    pub fn light() -> Theme {
        Theme {
            dark: false, primary: BLACK, on_primary: WHITE, background: WHITE, on_background: BLACK, surface: rgb(0xF7F7F9),
            on_surface: BLACK, surface_variant: rgb(0xF2F2F7), on_surface_variant: rgb(0x6E6E73), outline: rgb(0xE5E5EA),
            error: rgb(0xB3261E), font: Font::Default, t: Type::of(Font::Default),
        }
    }
    pub fn outline_variant(&self) -> Color { if self.dark { rgb(0x49454F) } else { rgb(0xCAC4D0) } }
    pub fn with_font(self, font: Font) -> Theme {
        Theme { font, t: Type::of(font), ..self }
    }
}
impl Type {
    fn of(font: Font) -> Type {
        let (family, ls): (Family, [f32; 9]) = match font {
            Font::Default => (Family::Sf, [-0.5, -0.4, -0.25, -0.2, 0.05, 0.2, 0.3, 0.25, 0.3]),
            Font::Legacy => (Family::SfLegacy, [-0.8, -0.7, -0.4, -0.3, -0.2, 0.0, 0.0, 0.0, 0.0]),
            Font::Persian => (Family::Vazirmatn, [0.0; 9]),
        };
        let own = |size, weight, i: usize| TS { family, ..TS::new(size, weight, ls[i]) };
        let theirs = |size, weight, spacing, height| TS { family, ..TS::material(size, weight, spacing, height) };
        Type {
            display_large: own(34.0, 800, 0),
            display_medium: theirs(45.0, 400, 0.0, 52.0),
            display_small: theirs(36.0, 400, 0.0, 44.0),
            headline_large: own(30.0, 800, 1),
            headline_medium: own(22.0, 700, 2),
            headline_small: theirs(24.0, 400, 0.0, 32.0),
            title_large: own(20.0, 700, 3),
            title_medium: own(16.0, 600, 4),
            title_small: theirs(14.0, 500, 0.1, 20.0),
            body_large: own(16.0, 400, 5),
            body_medium: own(14.0, 400, 6),
            body_small: theirs(12.0, 400, 0.4, 16.0),
            label_large: theirs(14.0, 500, 0.1, 20.0),
            label_medium: own(12.0, 600, 7),
            label_small: own(11.0, 600, 8),
        }
    }
}
