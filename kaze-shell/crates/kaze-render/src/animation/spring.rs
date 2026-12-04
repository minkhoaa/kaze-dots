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
        Self {
            value,
            target: value,
            velocity: 0.0,
            stiffness: stiffness.max(0.0),
            damping: damping.max(0.0),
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
    pub fn kds_micro(value: f32) -> Self {
        let mut spring = Self::new(value, 520.0, 46.0);
        spring.set_rest_threshold(0.004);
        spring
    }
    pub fn kds_snappy(value: f32) -> Self {
        let mut spring = Self::new(value, 360.0, 34.0);
        spring.set_rest_threshold(0.004);
        spring
    }
    pub fn kds_fluid(value: f32) -> Self {
        let mut spring = Self::new(value, 260.0, 28.0);
        spring.set_rest_threshold(0.004);
        spring
    }
    pub fn kds_gentle(value: f32) -> Self {
        let mut spring = Self::new(value, 220.0, 30.0);
        spring.set_rest_threshold(0.004);
        spring
    }
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn snap(&mut self, value: f32) {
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
        self.stiffness = stiffness.max(0.0);
        self.damping = damping.max(0.0);
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    pub fn velocity(&self) -> f32 {
        self.velocity
    }
    pub fn is_idle(&self) -> bool {
        (self.target - self.value).abs() <= self.threshold && self.velocity.abs() <= self.threshold
    }
    pub fn set_rest_threshold(&mut self, threshold: f32) {
        self.threshold = threshold.max(f32::EPSILON);
    }
    pub fn advance(&mut self, delta_seconds: f32) -> f32 {
        if self.is_idle() {
            self.value = self.target;
            self.velocity = 0.0;
            return self.value;
        }
        let dt = delta_seconds.clamp(0.0, 0.05) * 0.25;
        for _ in 0..4 {
            let acceleration =
                self.stiffness * (self.target - self.value) - self.damping * self.velocity;
            self.velocity += acceleration * dt;
            self.value += self.velocity * dt;
        }
        if self.is_idle() {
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
        self.time += delta_seconds.max(0.0);
        true
    }
    pub fn settle(&mut self) {
        self.active = false;
    }
}
