/// Damped harmonic spring solver for frame-paced Wayland UI animations.
///
/// Unit-specific convergence thresholds hard-snap to the target so surfaces can
/// stop requesting frame callbacks at rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
    pos_eps: f32,
    vel_eps: f32,
}

pub const SPRING_MAX_DT_SECS: f32 = 0.033;
pub const SPRING_POS_EPSILON: f32 = 0.25;
pub const SPRING_VEL_EPSILON: f32 = 0.5;

impl Spring {
    pub const fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self::with_eps(
            initial,
            stiffness,
            damping,
            SPRING_POS_EPSILON,
            SPRING_VEL_EPSILON,
        )
    }

    const fn with_eps(
        initial: f32,
        stiffness: f32,
        damping: f32,
        pos_eps: f32,
        vel_eps: f32,
    ) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness,
            damping,
            pos_eps,
            vel_eps,
        }
    }

    /// Snappy UI transition spring (~180ms settle, minimal overshoot).
    pub const fn snappy(initial: f32) -> Self {
        Self::new(initial, 360.0, 34.0)
    }

    /// Smooth morphing spring for pills / Dynamic Island (~240ms settle).
    pub const fn smooth(initial: f32) -> Self {
        Self::new(initial, 260.0, 28.0)
    }

    pub const fn expressive_fast(initial: f32) -> Self {
        Self::new(initial, 600.0, 34.0)
    }

    pub const fn expressive_default(initial: f32) -> Self {
        Self::new(initial, 380.0, 27.0)
    }

    pub const fn expressive_slow(initial: f32) -> Self {
        Self::new(initial, 220.0, 22.0)
    }

    pub const fn effects_fast(initial: f32) -> Self {
        Self::with_eps(initial, 520.0, 46.0, 0.004, 0.015)
    }

    pub const fn effects_default(initial: f32) -> Self {
        Self::with_eps(initial, 300.0, 35.0, 0.004, 0.015)
    }

    pub const fn unit_expressive(initial: f32) -> Self {
        Self::with_eps(initial, 420.0, 29.0, 0.004, 0.015)
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < self.pos_eps && self.velocity.abs() < self.vel_eps
    }

    /// Advances the spring by `dt_secs` (clamped to `<= 33ms`).
    /// Returns `true` if still animating, or `false` once converged and hard-snapped.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return true;
        }

        let dt = dt_secs.min(SPRING_MAX_DT_SECS);
        // Substeps keep stiff springs stable even at 33ms (30 FPS).
        let sub_dt = dt * 0.25;
        for _ in 0..4 {
            let disp = self.value - self.target;
            let acc = -self.stiffness * disp - self.damping * self.velocity;
            self.velocity += acc * sub_dt;
            self.value += self.velocity * sub_dt;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Closed,
    Opening,
    Open,
    Closing,
}

/// Visual presence is independent of input; closing surfaces release input immediately.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenceSpring {
    spatial: Spring,
    opacity: Spring,
}

impl Default for PresenceSpring {
    fn default() -> Self {
        Self {
            spatial: Spring::unit_expressive(0.0),
            opacity: Spring::effects_fast(0.0),
        }
    }
}

impl PresenceSpring {
    pub fn open(&mut self) {
        self.spatial.set_target(1.0);
        self.opacity.set_target(1.0);
    }

    pub fn close(&mut self) {
        self.spatial.set_target(0.0);
        self.opacity.set_target(0.0);
    }

    pub fn snap_open(&mut self) {
        self.spatial.snap(1.0);
        self.opacity.snap(1.0);
    }

    pub fn snap_closed(&mut self) {
        *self = Self::default();
    }

    pub fn state(&self) -> Presence {
        match (self.is_interactive(), self.is_animating()) {
            (false, false) => Presence::Closed,
            (true, true) => Presence::Opening,
            (true, false) => Presence::Open,
            (false, true) => Presence::Closing,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.state() != Presence::Closed
    }

    pub fn is_interactive(&self) -> bool {
        self.spatial.target == 1.0
    }

    pub fn is_animating(&self) -> bool {
        !self.spatial.is_settled() || !self.opacity.is_settled()
    }

    pub fn spatial(&self) -> f32 {
        self.spatial.value
    }

    pub fn opacity(&self) -> f32 {
        self.opacity.value.clamp(0.0, 1.0)
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        self.spatial.step(dt_secs) | self.opacity.step(dt_secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_hard_snaps_within_bounded_frames() {
        let mut s = Spring::snappy(0.0);
        assert!(!s.step(0.016));
        s.set_target(100.0);
        assert!(!s.is_settled());

        let mut frames = 0;
        while s.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "spring failed to settle within 2s");
        }
        assert!(frames >= 5, "spring should animate over multiple frames");
        assert_eq!(s.value, 100.0);
        assert_eq!(s.velocity, 0.0);
        assert!(s.is_settled());
        assert!(!s.step(1.0 / 60.0));
    }

    #[test]
    fn unit_springs_do_not_snap_a_quarter_of_the_way_from_the_target() {
        for hz in [30, 60, 144, 240] {
            for mut spring in [Spring::unit_expressive(0.76), Spring::effects_fast(0.76)] {
                spring.set_target(1.0);
                assert!(spring.step(1.0 / hz as f32));
                for _ in 0..hz {
                    spring.step(1.0 / hz as f32);
                }
                assert_eq!((spring.value, spring.velocity), (1.0, 0.0));
            }
        }
    }

    #[test]
    fn presence_releases_input_on_close_and_can_reverse() {
        let mut presence = PresenceSpring::default();
        assert_eq!(presence.state(), Presence::Closed);
        presence.open();
        assert_eq!(presence.state(), Presence::Opening);
        for _ in 0..60 {
            presence.step(1.0 / 60.0);
        }
        assert_eq!(presence.state(), Presence::Open);
        presence.close();
        assert_eq!(presence.state(), Presence::Closing);
        assert!(presence.is_visible());
        assert!(!presence.is_interactive());
        presence.step(1.0 / 60.0);
        let position = presence.spatial();
        presence.open();
        assert_eq!(presence.spatial(), position);
        assert_eq!(presence.state(), Presence::Opening);
        presence.snap_open();
        presence.close();
        for _ in 0..60 {
            presence.step(1.0 / 60.0);
        }
        assert_eq!(presence.state(), Presence::Closed);
        presence.open();
        presence.snap_closed();
        assert!(!presence.is_visible());
    }

    #[test]
    fn spring_clamps_large_dt_to_33ms_preventing_explosion() {
        let mut s1 = Spring::snappy(0.0);
        let mut s2 = Spring::snappy(0.0);
        s1.set_target(200.0);
        s2.set_target(200.0);

        s1.step(2.5);
        s2.step(SPRING_MAX_DT_SECS);
        assert_eq!(s1.value, s2.value);
        assert_eq!(s1.velocity, s2.velocity);
        assert!(s1.value.is_finite());
    }

    #[test]
    fn spring_handles_144hz_and_snap() {
        let mut s = Spring::smooth(180.0);
        s.set_target(420.0);
        let mut frames = 0;
        while s.step(1.0 / 144.0) {
            frames += 1;
            assert!(frames < 300, "144Hz spring must settle promptly");
        }
        assert_eq!(s.value, 420.0);
        s.snap(50.0);
        assert_eq!(s.value, 50.0);
        assert_eq!(s.target, 50.0);
        assert_eq!(s.velocity, 0.0);
        assert!(s.is_settled());
    }
}
