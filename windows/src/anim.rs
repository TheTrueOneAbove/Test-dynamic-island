//! Animation primitives.
//!
//! Springs are parameterised like SwiftUI / Core Animation: `response` (seconds for one
//! undamped period) and `damping` (fraction of critical damping). That makes presets
//! readable and lets every transition pick its own feel: a slightly bouncy expand, a
//! critically-damped collapse, a soft content fade.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub response: f32,
    pub damping: f32,
}

impl Preset {
    pub const fn new(response: f32, damping: f32) -> Self {
        Preset { response, damping }
    }
    #[inline]
    fn k(&self) -> f32 {
        let w = std::f32::consts::TAU / self.response.max(0.01);
        w * w
    }
    #[inline]
    fn c(&self) -> f32 {
        4.0 * std::f32::consts::PI * self.damping / self.response.max(0.01)
    }
}

/// Island grows: quick, with a small, lively overshoot (iOS "bouncy").
pub const EXPAND: Preset = Preset::new(0.46, 0.72);
/// Island shrinks: snappy, no wobble.
pub const COLLAPSE: Preset = Preset::new(0.38, 0.94);
/// Same-size content swaps (e.g. toast → toast).
pub const SWAP: Preset = Preset::new(0.34, 0.86);
/// Content opacity / scale / blur.
pub const CONTENT: Preset = Preset::new(0.30, 1.0);
/// Press feedback ("squish" while the mouse button is held).
pub const PRESS: Preset = Preset::new(0.22, 0.62);
/// Reduced-motion: no overshoot anywhere.
pub const CALM: Preset = Preset::new(0.30, 1.0);

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    pub p: Preset,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        Spring { x, v: 0.0, target: x, p: CONTENT }
    }

    pub fn with(x: f32, p: Preset) -> Self {
        Spring { x, v: 0.0, target: x, p }
    }

    /// Retarget, keeping the current velocity so interrupted animations stay continuous.
    pub fn set(&mut self, t: f32) {
        self.target = t;
    }

    pub fn set_with(&mut self, t: f32, p: Preset) {
        self.target = t;
        self.p = p;
    }

    /// Jump without animating.
    pub fn snap(&mut self, t: f32) {
        self.x = t;
        self.target = t;
        self.v = 0.0;
    }

    /// Exact-ish integration: semi-implicit Euler at ≥ 480 Hz sub-steps, so the result is
    /// independent of the display's refresh rate (60, 120, 144, 240 Hz all look identical).
    pub fn step(&mut self, dt: f32) {
        let (k, c) = (self.p.k(), self.p.c());
        let mut left = dt.clamp(0.0, 0.1);
        while left > 0.0 {
            let h = left.min(1.0 / 480.0);
            let a = k * (self.target - self.x) - c * self.v;
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
    }

    /// Settled relative to `scale` (e.g. 0.5 px for geometry, 0.002 for opacity).
    pub fn settled_eps(&self, eps: f32) -> bool {
        (self.target - self.x).abs() < eps && self.v.abs() < eps * 4.0
    }

    pub fn settled(&self) -> bool {
        self.settled_eps(0.05)
    }

    pub fn finish(&mut self) {
        self.x = self.target;
        self.v = 0.0;
    }
}

#[inline]
pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Smooth Hermite step.
#[inline]
pub fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
