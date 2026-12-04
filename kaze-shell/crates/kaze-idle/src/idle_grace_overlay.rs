use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerSpec {
    pub namespace: &'static str,
    pub exclusive_zone: i32,
    pub keyboard_interactive: bool,
    pub accepts_input: bool,
    pub overlay: bool,
    pub anchors: [bool; 4],
}

pub const GRACE_LAYER: LayerSpec = LayerSpec {
    namespace: "kaze-idle-grace",
    exclusive_zone: -1,
    keyboard_interactive: false,
    accepts_input: false,
    overlay: true,
    anchors: [true; 4],
};

pub trait OverlayBackend {
    type Output: Copy + Ord;
    type Surface;

    fn eligible_outputs(&self) -> BTreeSet<Self::Output>;
    fn create(&mut self, output: Self::Output, spec: LayerSpec) -> Option<Self::Surface>;
    fn paint_black(&mut self, surface: &Self::Surface, alpha: f32);
    fn request_frame(&mut self, surface: &Self::Surface);
    fn destroy(&mut self, surface: Self::Surface);
}

pub trait OverlayEvents: OverlayBackend {
    fn take_ready_outputs(&mut self) -> BTreeSet<Self::Output>;
}

struct Instance<S> {
    surface: S,
    start: Option<Instant>,
    done: bool,
}

pub struct IdleGraceOverlay<B: OverlayBackend> {
    backend: B,
    surfaces: BTreeMap<B::Output, Instance<B::Surface>>,
    fade: Duration,
    generation: Option<u64>,
    outputs: BTreeSet<B::Output>,
}

impl<B: OverlayBackend> IdleGraceOverlay<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            surfaces: BTreeMap::new(),
            fade: Duration::ZERO,
            generation: None,
            outputs: BTreeSet::new(),
        }
    }

    pub(crate) fn active_generation(&self) -> Option<u64> {
        self.generation
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn show(&mut self, generation: u64, fade: Duration) -> Option<u64> {
        self.hide();
        self.fade = fade.max(Duration::from_millis(1));
        self.generation = Some(generation);
        self.outputs = self.backend.eligible_outputs();
        for &output in &self.outputs {
            if let Some(surface) = self.backend.create(output, GRACE_LAYER) {
                self.backend.request_frame(&surface);
                self.surfaces.insert(
                    output,
                    Instance {
                        surface,
                        start: None,
                        done: false,
                    },
                );
            }
        }
        if self.surfaces.is_empty() {
            self.generation.take()
        } else {
            None
        }
    }

    pub fn frame(&mut self, generation: u64, output: B::Output, now: Instant) -> Option<u64> {
        if self.generation != Some(generation) {
            return None;
        }
        let instance = self.surfaces.get_mut(&output)?;
        if instance.done {
            return None;
        }
        let start = *instance.start.get_or_insert(now);
        let t =
            (now.saturating_duration_since(start).as_secs_f32() / self.fade.as_secs_f32()).min(1.);
        let alpha = if t < 0.5 {
            4. * t.powi(3)
        } else {
            1. - (-2. * t + 2.).powi(3) / 2.
        };
        self.backend.paint_black(&instance.surface, alpha);
        instance.done = t >= 1.;
        if !instance.done {
            self.backend.request_frame(&instance.surface);
        }
        if self.surfaces.values().all(|item| item.done) {
            self.generation.take()
        } else {
            None
        }
    }

    pub fn outputs_changed(&mut self) {
        if !self.surfaces.is_empty() && self.outputs != self.backend.eligible_outputs() {
            self.hide();
        }
    }

    pub fn hide(&mut self) {
        self.generation = None;
        self.outputs.clear();
        for (_, instance) in std::mem::take(&mut self.surfaces) {
            self.backend.destroy(instance.surface);
        }
    }
}

impl<B: OverlayBackend> Drop for IdleGraceOverlay<B> {
    fn drop(&mut self) {
        self.hide();
    }
}
