//! Compose's animation maths: the same spring solver, tweens and easings, so a ported screen moves
//! as it did with its numbers unchanged.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Linear,
    /// `CubicBezierEasing(a, b, c, d)`.
    Cubic(f32, f32, f32, f32),
}
pub const FAST_OUT_SLOW_IN: Ease = Ease::Cubic(0.4, 0.0, 0.2, 1.0);
pub const LINEAR_OUT_SLOW_IN: Ease = Ease::Cubic(0.0, 0.0, 0.2, 1.0);
pub const FAST_OUT_LINEAR_IN: Ease = Ease::Cubic(0.4, 0.0, 1.0, 1.0);

impl Ease {
    pub fn at(self, x: f32) -> f32 {
        match self {
            Ease::Linear => x,
            _ if x <= 0.0 => 0.0,
            _ if x >= 1.0 => 1.0,
            Ease::Cubic(a, b, c, d) => {
                let curve = |p: f32, q: f32, t: f32| {
                    let u = 1.0 - t;
                    3.0 * u * u * t * p + 3.0 * u * t * t * q + t * t * t
                };
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                let mut t = x;
                for _ in 0..24 {
                    let at = curve(a, c, t);
                    if (at - x).abs() < 1e-5 {
                        break;
                    }
                    if at < x { lo = t } else { hi = t }
                    t = (lo + hi) / 2.0;
                }
                curve(b, d, t)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spec {
    Snap,
    /// Damping ratio, stiffness, and how near to the target counts as there.
    Spring(f32, f32, f32),
    /// Milliseconds, delay before it, easing.
    Tween(f32, f32, Ease),
}
/// Compose's `spring()` for a fraction.
pub const SPRING: Spec = Spec::Spring(1.0, 1500.0, 0.01);
pub const fn spring(damping: f32, stiffness: f32) -> Spec {
    Spec::Spring(damping, stiffness, 0.01)
}
/// A spring over pixels, which has arrived sooner.
pub const fn spring_px(damping: f32, stiffness: f32) -> Spec {
    Spec::Spring(damping, stiffness, 0.5)
}
pub const fn tween(ms: f32) -> Spec {
    Spec::Tween(ms, 0.0, FAST_OUT_SLOW_IN)
}
pub const fn tween_with(ms: f32, ease: Ease) -> Spec {
    Spec::Tween(ms, 0.0, ease)
}
pub const fn tween_after(ms: f32, delay: f32) -> Spec {
    Spec::Tween(ms, delay, FAST_OUT_SLOW_IN)
}

/// Where a spring let go at `x` from its target with speed `v` is after `t` seconds.
pub fn spring_at(x: f32, v: f32, damping: f32, stiffness: f32, t: f32) -> (f32, f32) {
    let (x, v, z, t) = (x as f64, v as f64, damping as f64, t as f64);
    let w = (stiffness as f64).sqrt();
    let (at, speed) = if z > 1.0 {
        let s = w * (z * z - 1.0).sqrt();
        let (p, m) = (-z * w + s, -z * w - s);
        let b = (m * x - v) / (m - p);
        let a = x - b;
        (a * (m * t).exp() + b * (p * t).exp(), a * m * (m * t).exp() + b * p * (p * t).exp())
    } else if z == 1.0 {
        let (a, b) = (x, v + w * x);
        let e = (-w * t).exp();
        ((a + b * t) * e, (a + b * t) * e * -w + b * e)
    } else {
        let wd = w * (1.0 - z * z).sqrt();
        let (c, s) = (x, (z * w * x + v) / wd);
        let e = (-z * w * t).exp();
        let (sin, cos) = (wd * t).sin_cos();
        let at = e * (c * cos + s * sin);
        (at, at * -z * w + e * (-wd * c * sin + wd * s * cos))
    };
    (at as f32, speed as f32)
}

/// One moving number: Compose's `Animatable<Float>`.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    from: f32,
    from_velocity: f32,
    since: f64,
    spec: Spec,
    pub running: bool,
}

impl Anim {
    pub fn new(value: f32) -> Self {
        Anim { value, velocity: 0.0, target: value, from: value, from_velocity: 0.0, since: 0.0, spec: Spec::Snap, running: false }
    }
    pub fn snap(&mut self, value: f32) {
        *self = Anim::new(value);
    }
    /// Sets off for `target`, carrying the speed it has. Asking for where it is already going changes nothing.
    pub fn to(&mut self, target: f32, spec: Spec, now: f64) {
        if self.target == target && (self.running || self.value == target) {
            return;
        }
        self.launch(target, self.velocity, spec, now);
    }
    pub fn launch(&mut self, target: f32, velocity: f32, spec: Spec, now: f64) {
        if spec == Spec::Snap {
            return self.snap(target);
        }
        self.target = target;
        self.from = self.value;
        self.from_velocity = velocity;
        self.velocity = velocity;
        self.since = now;
        self.spec = spec;
        self.running = true;
    }
    /// Brings it up to `now`; true while there is more to come.
    pub fn tick(&mut self, now: f64) -> bool {
        if !self.running {
            return false;
        }
        let t = (now - self.since).max(0.0) as f32;
        match self.spec {
            Spec::Snap => self.running = false,
            Spec::Spring(z, k, near) => {
                let (x, v) = spring_at(self.from - self.target, self.from_velocity, z, k, t);
                self.value = self.target + x;
                self.velocity = v;
                if x.abs() < near && v.abs() * 0.02 < near {
                    self.running = false;
                }
            }
            Spec::Tween(ms, delay, ease) => {
                let p = if ms <= 0.0 { 1.0 } else { ((t * 1000.0 - delay) / ms).clamp(0.0, 1.0) };
                self.value = self.from + (self.target - self.from) * ease.at(p);
                self.velocity = 0.0;
                if t * 1000.0 >= ms + delay {
                    self.running = false;
                }
            }
        }
        if !self.running {
            self.value = self.target;
            self.velocity = 0.0;
        }
        self.running
    }
}

/// Speed of a finger or mouse over its last tenth of a second.
#[derive(Default, Clone)]
pub struct Speed(Vec<(f64, f32, f32)>);
impl Speed {
    pub fn add(&mut self, t: f64, x: f32, y: f32) {
        self.0.push((t, x, y));
        if self.0.len() > 20 {
            self.0.remove(0);
        }
    }
    pub fn get(&self, now: f64) -> (f32, f32) {
        let recent: Vec<_> = self.0.iter().filter(|p| now - p.0 < 0.1).collect();
        let (Some(a), Some(b)) = (recent.first(), recent.last()) else { return (0.0, 0.0) };
        let t = (b.0 - a.0) as f32;
        if t < 0.004 { (0.0, 0.0) } else { ((b.1 - a.1) / t, (b.2 - a.2) / t) }
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn springs_and_tweens_arrive() {
        for spec in [SPRING, spring(0.5, 200.0), tween(300.0), tween_after(100.0, 50.0), spring_px(1.5, 400.0)] {
            let mut a = Anim::new(0.0);
            a.to(100.0, spec, 0.0);
            let mut t = 0.0;
            while a.tick(t) {
                t += 1.0 / 60.0;
                assert!(t < 5.0, "{spec:?} never arrives");
            }
            assert_eq!(a.value, 100.0);
        }
    }
    #[test]
    fn a_new_target_keeps_the_speed() {
        let mut a = Anim::new(0.0);
        a.to(100.0, spring(1.0, 400.0), 0.0);
        a.tick(0.05);
        let v = a.velocity;
        assert!(v > 100.0);
        a.to(0.0, spring(1.0, 400.0), 0.05);
        a.tick(0.05);
        assert!((a.velocity - v).abs() < 1.0);
    }
    #[test]
    fn easing_is_the_bezier() {
        assert!((FAST_OUT_SLOW_IN.at(0.5) - 0.7756).abs() < 0.002);
    }
}
