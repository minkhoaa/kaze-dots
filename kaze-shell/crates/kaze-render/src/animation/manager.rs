use super::Easing;
use std::time::{Duration, Instant};

pub type AnimationId = u32;

type Setter = Box<dyn FnMut(f32)>;
pub type Completion = Box<dyn FnOnce()>;

struct Entry {
    id: AnimationId,
    owner: Option<usize>,
    respect_motion: bool,
    start: f32,
    end: f32,
    duration_ms: f32,
    started: Instant,
    easing: Easing,
    setter: Option<Setter>,
    completion: Option<Completion>,
}

pub struct AnimationManager {
    entries: Vec<Entry>,
    next_id: AnimationId,
    reduced_motion: bool,
    speed: f32,
}

impl Default for AnimationManager {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            reduced_motion: false,
            speed: 1.0,
        }
    }
}

impl AnimationManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(0.05, 4.0);
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion == reduced {
            return;
        }
        self.reduced_motion = reduced;
        if reduced {
            let now = Instant::now();
            for entry in &mut self.entries {
                if entry.respect_motion {
                    if let Some(setter) = entry.setter.as_mut() {
                        setter(entry.end);
                    }
                    entry.start = entry.end;
                    entry.duration_ms = 1.0;
                    entry.started = now.checked_sub(Duration::from_millis(1)).unwrap_or(now);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn animate(
        &mut self,
        from: f32,
        to: f32,
        duration_ms: f32,
        easing: Easing,
        setter: impl FnMut(f32) + 'static,
        completion: Option<Completion>,
        owner: Option<usize>,
    ) -> AnimationId {
        self.animate_inner(
            from,
            to,
            duration_ms,
            easing,
            Some(Box::new(setter)),
            completion,
            owner,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn animate_timer(
        &mut self,
        from: f32,
        to: f32,
        duration_ms: f32,
        easing: Easing,
        setter: impl FnMut(f32) + 'static,
        completion: Option<Completion>,
        owner: Option<usize>,
    ) -> AnimationId {
        self.animate_inner(
            from,
            to,
            duration_ms,
            easing,
            Some(Box::new(setter)),
            completion,
            owner,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn animate_inner(
        &mut self,
        from: f32,
        to: f32,
        duration_ms: f32,
        easing: Easing,
        mut setter: Option<Setter>,
        completion: Option<Completion>,
        owner: Option<usize>,
        respect_motion: bool,
    ) -> AnimationId {
        let reduced = respect_motion && self.reduced_motion;
        if reduced {
            if let Some(callback) = setter.as_mut() {
                callback(to);
            }
            if completion.is_none() {
                return 0;
            }
        }
        let duration = if reduced {
            1.0
        } else if respect_motion {
            duration_ms / self.speed
        } else {
            duration_ms
        };
        if !duration.is_finite() || duration <= 0.0 {
            if !reduced {
                if let Some(callback) = setter.as_mut() {
                    callback(to);
                }
                if let Some(callback) = completion {
                    callback();
                }
            }
            return 0;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let now = Instant::now();
        self.entries.push(Entry {
            id,
            owner,
            respect_motion,
            start: if reduced { to } else { from },
            end: to,
            duration_ms: duration,
            started: if reduced {
                now.checked_sub(Duration::from_millis(1)).unwrap_or(now)
            } else {
                now
            },
            easing,
            setter,
            completion,
        });
        id
    }

    pub fn cancel(&mut self, id: AnimationId) {
        self.entries.retain(|entry| entry.id != id);
    }

    pub fn cancel_all(&mut self) {
        self.entries.clear();
    }

    pub fn cancel_for_owner(&mut self, owner: usize) {
        self.entries.retain(|entry| entry.owner != Some(owner));
    }

    pub fn tick(&mut self, _delta_ms: f32) {
        let now = Instant::now();
        let mut completed = Vec::new();
        for entry in &mut self.entries {
            let elapsed_ms = now.duration_since(entry.started).as_secs_f32() * 1000.0;
            let t = if entry.duration_ms > 0.0 {
                (elapsed_ms / entry.duration_ms).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if let Some(setter) = entry.setter.as_mut() {
                setter(entry.start + (entry.end - entry.start) * entry.easing.sample(t));
            }
            if t >= 1.0 {
                if let Some(callback) = entry.completion.take() {
                    completed.push(callback);
                }
            }
        }
        self.entries.retain(|entry| {
            let elapsed_ms = now.duration_since(entry.started).as_secs_f32() * 1000.0;
            entry.duration_ms > 0.0 && elapsed_ms < entry.duration_ms
        });
        for callback in completed {
            callback();
        }
    }

    pub fn has_active(&self) -> bool {
        !self.entries.is_empty()
    }
}
