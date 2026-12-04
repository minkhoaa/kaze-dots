use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum UiPhase {
    #[default]
    Idle,
    PrepareFrame,
    Update,
    Layout,
    Render,
}

thread_local! {
    static CURRENT: Cell<UiPhase> = const { Cell::new(UiPhase::Idle) };
}

pub fn current_ui_phase() -> UiPhase {
    CURRENT.get()
}

pub const fn ui_phase_name(phase: UiPhase) -> &'static str {
    match phase {
        UiPhase::Idle => "Idle",
        UiPhase::PrepareFrame => "PrepareFrame",
        UiPhase::Update => "Update",
        UiPhase::Layout => "Layout",
        UiPhase::Render => "Render",
    }
}

#[must_use]
pub struct UiPhaseScope {
    previous: UiPhase,
    thread: PhantomData<Rc<()>>,
}

impl UiPhaseScope {
    pub fn new(phase: UiPhase) -> Self {
        Self {
            previous: CURRENT.replace(phase),
            thread: PhantomData,
        }
    }
}

impl Drop for UiPhaseScope {
    fn drop(&mut self) {
        CURRENT.set(self.previous);
    }
}

pub fn ui_assert_scene_mutation_allowed(operation: &str) {
    ui_assert_not_rendering(operation);
}

pub fn ui_assert_not_rendering(operation: &str) {
    let phase = current_ui_phase();
    if cfg!(debug_assertions) && phase == UiPhase::Render {
        super::log::Logger::new("ui_phase").error(format_args!(
            "UI phase violation: {operation} is not allowed during {}",
            ui_phase_name(phase)
        ));
        std::process::abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_restore_previous_phase_per_thread() {
        let update = UiPhaseScope::new(UiPhase::Update);
        {
            let _render = UiPhaseScope::new(UiPhase::Render);
            assert_eq!(ui_phase_name(current_ui_phase()), "Render");
            assert_eq!(
                std::thread::spawn(current_ui_phase).join().expect("thread"),
                UiPhase::Idle
            );
        }
        ui_assert_scene_mutation_allowed("update");
        assert_eq!(current_ui_phase(), UiPhase::Update);
        drop(update);
        assert_eq!(current_ui_phase(), UiPhase::Idle);
    }
}
