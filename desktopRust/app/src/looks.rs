//! The colours of covers: what a page is tinted with, and what moves behind a player.
use crate::art;
use crate::state::State;
use bcore::palette::{Palette, Seed};
use kit::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub struct Look { pub seed: Seed, pub mesh: [Color; 4] }
#[derive(Default)]
pub struct Looks { known: HashMap<String, Option<Look>>, asked: HashMap<String, f64>, order: Vec<String> }

impl State {
    /// The colours of the picture at `url`, once they are known.
    pub fn look(&mut self, url: &str) -> Option<Look> {
        if url.is_empty() { return None }
        if let Some(l) = self.looks.known.get(url) {
            if l.is_some() { return *l }
            // It could not be had; it may by now.
            if self.now - self.looks.asked.get(url).copied().unwrap_or(0.0) < 20.0 { return None }
            self.looks.known.remove(url);
            self.looks.asked.remove(url);
        }
        if !self.looks.asked.contains_key(url) {
            self.looks.asked.insert(url.into(), self.now);
            let key = url.to_string();
            self.tasks.run(move || (look_of(&key), key), |st, (look, key)| {
                let l = &mut st.looks;
                l.order.push(key.clone());
                l.known.insert(key, look);
                if l.order.len() > 200 {
                    let old = l.order.remove(0);
                    l.known.remove(&old);
                    l.asked.remove(&old);
                }
            });
        }
        None
    }
}
fn look_of(url: &str) -> Option<Look> {
    let p = decode_rough(&crate::net::picture(url)?, 128)?;
    let px: Vec<u32> = p.data.chunks_exact(4).map(|c| 0xff00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    let (w, h) = (p.w as usize, p.h as usize);
    Some(Look { seed: Seed::of(&px, w, h)?, mesh: mesh_of(&px, w, h) })
}
/// Four colours of a picture unlike each other, the commonest first.
fn mesh_of(px: &[u32], w: usize, h: usize) -> [Color; 4] {
    let mut kept: Vec<[f32; 3]> = vec![];
    for c in bcore::palette::common(px, w, h, 24) {
        let c = bcore::palette::to_hsl(c);
        let near = |k: &[f32; 3]| { let g = (k[0] - c[0]).abs(); g.min(360.0 - g) < 15.0 && (k[2] - c[2]).abs() < 0.12 };
        if !kept.iter().any(near) { kept.push(c) }
    }
    if kept.is_empty() { return art::FALLBACK }
    let n = kept.len();
    let mut step = 1.0;
    while kept.len() < 4 {
        let [h, s, l] = kept[(kept.len() - n) % n];
        kept.push([(h + 24.0 * step) % 360.0, s, (l + 0.12 * step).clamp(0.2, 0.7)]);
        step += 1.0;
    }
    std::array::from_fn(|i| art::from_hsl(kept[i]))
}

/// A page's colours, as the drawing takes them.
#[derive(Clone, Copy, PartialEq)]
pub struct Tint { pub background: Color, pub wash: Color, pub elevated: Color, pub accent: Color, pub on: Color, pub on_soft: Color, pub divider: Color }
impl Tint {
    pub fn plain(t: &Theme) -> Tint {
        Tint { background: t.background, wash: t.background, elevated: t.surface_variant, accent: t.primary, on: t.on_background, on_soft: t.on_surface_variant, divider: t.outline }
    }
    fn of(p: Palette) -> Tint {
        Tint { background: argb(p.background), wash: argb(p.wash), elevated: argb(p.elevated), accent: argb(p.accent), on: argb(p.on), on_soft: argb(p.on_soft), divider: argb(p.divider) }
    }
}
impl State {
    /// The colours of a page showing the picture at `url`, fading in when they arrive after the page did.
    pub fn tint(&mut self, ui: &mut Ui, url: &str) -> Tint { self.tint_with(ui, url, None) }
    /// The same, for a page whose background and accent are known already.
    pub fn tint_with(&mut self, ui: &mut Ui, url: &str, known: Option<(u32, u32)>) -> Tint {
        let t = ui.theme;
        let seed = known.map(|c| Seed::from_colors(c.0, c.1)).or_else(|| self.look(url).map(|l| l.seed));
        let first = ui.remember_for(url, || seed.is_some()).get();
        let to = seed.map_or_else(|| Tint::plain(&t), |s| Tint::of(s.palette(t.dark)));
        let spec = if first { Spec::Snap } else { tween(260.0) };
        Tint {
            background: ui.anim_color(to.background, spec), wash: ui.anim_color(to.wash, spec), elevated: ui.anim_color(to.elevated, spec),
            accent: ui.anim_color(to.accent, spec), on: ui.anim_color(to.on, spec), on_soft: ui.anim_color(to.on_soft, spec), divider: ui.anim_color(to.divider, spec),
        }
    }
}
