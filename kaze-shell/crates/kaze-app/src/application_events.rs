pub trait ShellActionHost: Send + Sync {
    fn dispatch_action(&self, action: &str) -> Result<(), String>;
}

pub fn trigger_shell_action(
    host: Option<&dyn crate::application_ui::UiSurfaceHost>,
    action: &str,
) -> Result<(), String> {
    host.ok_or_else(|| "UI action requested without a UI delegate".to_owned())?
        .dispatch_action(action)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationEvent {
    ConfigReloaded,
    BatteryWarning,
    IdleChanged(bool),
}

pub trait ApplicationEventHost {
    fn config_reloaded(&mut self) {}
    fn battery_warning(&mut self) {}
    fn idle_changed(&mut self, _idle: bool) {}
}

pub fn route_event(host: &mut impl ApplicationEventHost, event: ApplicationEvent) {
    match event {
        ApplicationEvent::ConfigReloaded => host.config_reloaded(),
        ApplicationEvent::BatteryWarning => host.battery_warning(),
        ApplicationEvent::IdleChanged(idle) => host.idle_changed(idle),
    }
}

#[cfg(test)]
mod tests {
    use super::trigger_shell_action;
    use crate::application_ui::UiSurfaceHost;
    use std::sync::Mutex;

    #[derive(Default)]
    struct ActionHost(Mutex<Vec<String>>);

    impl UiSurfaceHost for ActionHost {
        fn dispatch_action(&self, action: &str) -> Result<(), String> {
            match self.0.lock() {
                Ok(mut actions) => actions.push(action.to_owned()),
                Err(_) => return Err("action log poisoned".to_owned()),
            }
            Ok(())
        }

        fn status_snapshot(&self) -> Result<crate::application_ui::UiStatusSnapshot, String> {
            Ok(crate::application_ui::UiStatusSnapshot::default())
        }
    }

    #[test]
    fn shell_action_reaches_ui_delegate() {
        let host = ActionHost::default();
        assert!(trigger_shell_action(Some(&host), "open-panel").is_ok());
        match host.0.lock() {
            Ok(actions) => assert_eq!(actions.as_slice(), &[String::from("open-panel")]),
            Err(_) => panic!("action log poisoned"),
        };
    }
}
