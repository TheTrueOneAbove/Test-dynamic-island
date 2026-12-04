//! Tiny spring integrator. Slightly under-damped so the island "bounces" a little.
#[derive(Clone, Copy)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        Spring { x, v: 0.0, target: x }
    }

    pub fn set(&mut self, t: f32) {
        self.target = t;
    }

    /// Semi-implicit Euler in fixed sub-steps so large frame gaps stay stable.
    pub fn step(&mut self, dt: f32, stiffness: f32, damping: f32) {
        let mut left = dt.min(0.05);
        while left > 0.0 {
            let h = left.min(1.0 / 240.0);
            let a = stiffness * (self.target - self.x) - damping * self.v;
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
    }

    pub fn settled(&self) -> bool {
        (self.target - self.x).abs() < 0.04 && self.v.abs() < 0.08
    }

    pub fn finish(&mut self) {
        self.x = self.target;
        self.v = 0.0;
    }
}
