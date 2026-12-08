#[derive(Clone, Copy, Debug)]
pub struct SpringAnimation {
    value: f32,
    target: f32,
    velocity: f32,
    stiffness: f32,
    damping: f32,
    threshold: f32,
}

impl SpringAnimation {
    pub fn new(value: f32, stiffness: f32, damping: f32) -> Self {
        let value = if value.is_finite() { value } else { 0.0 };
        let stiffness = if stiffness.is_finite() {
            stiffness.max(0.0)
        } else {
            0.0
        };
        let damping = if damping.is_finite() {
            damping.max(0.0)
        } else {
            0.0
        };
        Self {
            value,
            target: value,
            velocity: 0.0,
            stiffness,
            damping,
            threshold: 0.001,
        }
    }
    pub fn expressive_spatial(value: f32) -> Self {
        let mut spring = Self::new(value, 380.0, 26.0);
        spring.set_rest_threshold(0.0005);
        spring
    }
    pub fn expressive_fast(value: f32) -> Self {
        let mut spring = Self::new(value, 560.0, 34.0);
        spring.set_rest_threshold(0.0005);
        spring
    }
    pub fn critically_damped(value: f32) -> Self {
        let mut spring = Self::new(value, 420.0, 41.0);
        spring.set_rest_threshold(0.0005);
        spring
    }
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        } else if !self.target.is_finite() {
            self.target = 0.0;
        }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn snap(&mut self, value: f32) {
        let value = if value.is_finite() { value } else { 0.0 };
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }
    pub fn set_velocity(&mut self, velocity: f32) {
        if velocity.is_finite() {
            self.velocity = velocity;
        }
    }
    pub fn set_params(&mut self, stiffness: f32, damping: f32) {
        if stiffness.is_finite() {
            self.stiffness = stiffness.max(0.0);
        }
        if damping.is_finite() {
            self.damping = damping.max(0.0);
        }
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    pub fn velocity(&self) -> f32 {
        self.velocity
    }
    pub fn is_idle(&self) -> bool {
        if !self.value.is_finite()
            || !self.target.is_finite()
            || !self.velocity.is_finite()
            || !self.stiffness.is_finite()
            || !self.damping.is_finite()
            || !self.threshold.is_finite()
        {
            return true;
        }
        let scale = self.target.abs().max(self.value.abs()).max(1.0);
        let pos_tol = self.threshold.max(scale * 1.0e-4);
        let vel_tol = self.threshold.max(pos_tol * self.stiffness.sqrt().max(1.0));
        (self.target - self.value).abs() <= pos_tol && self.velocity.abs() <= vel_tol
    }
    pub fn set_rest_threshold(&mut self, threshold: f32) {
        if threshold.is_finite() {
            self.threshold = threshold.max(f32::EPSILON);
        }
    }
    pub fn advance(&mut self, delta_seconds: f32) -> f32 {
        if !self.value.is_finite() || !self.target.is_finite() || !self.velocity.is_finite() {
            let safe = if self.target.is_finite() {
                self.target
            } else if self.value.is_finite() {
                self.value
            } else {
                0.0
            };
            self.value = safe;
            self.target = safe;
            self.velocity = 0.0;
            return self.value;
        }
        if self.is_idle() {
            self.value = self.target;
            self.velocity = 0.0;
            return self.value;
        }
        if !delta_seconds.is_finite() {
            return self.value;
        }
        let dt = delta_seconds.clamp(0.0, 0.05) * 0.25;
        for _ in 0..4 {
            let acceleration =
                self.stiffness * (self.target - self.value) - self.damping * self.velocity;
            self.velocity += acceleration * dt;
            self.value += self.velocity * dt;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() || self.is_idle() {
            self.value = self.target;
            self.velocity = 0.0;
        }
        self.value
    }
}

#[derive(Default)]
pub struct AnimationClock {
    active: bool,
    time: f64,
}

impl AnimationClock {
    pub fn start(&mut self) {
        self.active = true;
    }
    pub fn stop(&mut self) {
        self.active = false;
    }
    pub fn is_active(&self) -> bool {
        self.active
    }
    pub fn time(&self) -> f64 {
        self.time
    }
    pub fn frame(&mut self, delta_seconds: f64) -> bool {
        if !self.active {
            return false;
        }
        if delta_seconds.is_finite() {
            self.time += delta_seconds.max(0.0);
        }
        true
    }
    pub fn settle(&mut self) {
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::SpringAnimation;

    #[test]
    fn pixel_coordinate_spring_converges_without_ulp_stall() {
        let mut spring = SpringAnimation::expressive_fast(1400.0);
        spring.set_target(1500.0);
        for _ in 0..180 {
            spring.advance(1.0 / 75.0);
        }
        assert!(spring.is_idle());
        assert_eq!(spring.value(), 1500.0);
    }

    #[test]
    fn non_finite_inputs_never_trap_spring_active() {
        let mut spring = SpringAnimation::new(f32::NAN, f32::INFINITY, f32::NAN);
        assert!(spring.is_idle());
        assert_eq!(spring.value(), 0.0);

        spring.snap(10.0);
        spring.set_target(f32::NAN);
        assert!(spring.is_idle());
        assert_eq!(spring.target(), 10.0);

        spring.set_target(20.0);
        let v = spring.advance(f32::NAN);
        assert!(v.is_finite());

        spring.snap(f32::INFINITY);
        assert!(spring.is_idle());
        assert_eq!(spring.value(), 0.0);

        let mut extreme = SpringAnimation::new(0.0, f32::MAX, 0.0);
        extreme.set_target(100.0);
        let settled = extreme.advance(0.05);
        assert!(settled.is_finite());
        assert!(extreme.is_idle());
    }
}
