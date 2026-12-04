use crate::core::log::{set_log_level, LogLevel, Logger};

pub const BUS_NAME: &str = "dev.kaze.Debug";
pub const OBJECT_PATH: &str = "/dev/kaze-shell/Debug";
pub const INTERFACE: &str = "dev.kaze.Debug";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Urgency {
    Low = 0,
    Normal = 1,
    Critical = 2,
}

impl From<u8> for Urgency {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Low,
            2 => Self::Critical,
            _ => Self::Normal,
        }
    }
}

pub const METHODS: [Method; 3] = [
    Method {
        name: "EmitInternalNotification",
        inputs: &[
            ("app_name", "s"),
            ("summary", "s"),
            ("body", "s"),
            ("timeout", "i"),
            ("urgency", "y"),
        ],
        output: ("id", "u"),
    },
    Method {
        name: "SetVerboseLogs",
        inputs: &[("enabled", "b")],
        output: ("success", "b"),
    },
    Method {
        name: "GetVerboseLogs",
        inputs: &[],
        output: ("enabled", "b"),
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Method {
    pub name: &'static str,
    pub inputs: &'static [(&'static str, &'static str)],
    pub output: (&'static str, &'static str),
}

pub trait NotificationSink {
    fn add_internal(
        &mut self,
        app_name: &str,
        summary: &str,
        body: &str,
        urgency: Urgency,
        timeout: i32,
    ) -> u32;
}

pub trait SessionBus<N: NotificationSink> {
    type Error;
    type Registration;

    fn request_name(&mut self, name: &str) -> Result<(), Self::Error>;

    fn register_object(
        &mut self,
        path: &str,
        interface: &str,
        methods: &[Method],
        service: DebugService<N>,
    ) -> Result<Self::Registration, Self::Error>;
}

pub struct DebugService<N: NotificationSink> {
    notifications: N,
    verbose_logs: bool,
}

impl<N: NotificationSink> DebugService<N> {
    pub fn new(notifications: N) -> Self {
        Self {
            notifications,
            verbose_logs: false,
        }
    }

    pub fn register<B: SessionBus<N>>(self, bus: &mut B) -> Result<B::Registration, B::Error> {
        bus.request_name(BUS_NAME)?;
        bus.register_object(OBJECT_PATH, INTERFACE, &METHODS, self)
    }

    pub fn emit_internal_notification(
        &mut self,
        app_name: &str,
        summary: &str,
        body: &str,
        timeout: i32,
        urgency: u8,
    ) -> u32 {
        let id = self
            .notifications
            .add_internal(app_name, summary, body, urgency.into(), timeout);
        Logger::new("debug").info(format_args!(
            "debug internal notification emitted id={id} app=\"{app_name}\""
        ));
        id
    }

    pub fn set_verbose_logs(&mut self, enabled: bool) -> bool {
        self.verbose_logs = enabled;
        set_log_level(if enabled {
            LogLevel::Debug
        } else {
            LogLevel::Info
        });
        let state = if enabled { "enabled" } else { "disabled" };
        Logger::new("debug").info(format_args!("debug verbose logs {state}"));
        true
    }

    pub fn get_verbose_logs(&self) -> bool {
        self.verbose_logs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::log::current_log_level;

    struct Sink(Vec<(Urgency, i32)>);
    impl NotificationSink for Sink {
        fn add_internal(
            &mut self,
            app_name: &str,
            summary: &str,
            body: &str,
            urgency: Urgency,
            timeout: i32,
        ) -> u32 {
            assert_eq!((app_name, summary, body), ("app", "title", "body"));
            self.0.push((urgency, timeout));
            self.0.len() as u32
        }
    }

    struct Bus(bool);
    impl SessionBus<Sink> for Bus {
        type Error = &'static str;
        type Registration = DebugService<Sink>;

        fn request_name(&mut self, name: &str) -> Result<(), Self::Error> {
            assert_eq!(name, "dev.kaze.Debug");
            if !self.0 {
                return Err("name unavailable");
            }
            self.0 = false;
            Ok(())
        }

        fn register_object(
            &mut self,
            path: &str,
            interface: &str,
            methods: &[Method],
            service: DebugService<Sink>,
        ) -> Result<Self::Registration, Self::Error> {
            assert!(!self.0);
            assert_eq!(
                (path, interface),
                ("/dev/kaze-shell/Debug", "dev.kaze.Debug")
            );
            assert_eq!(methods, METHODS);
            Ok(service)
        }
    }

    #[test]
    fn registers_contract_and_forwards_payload_and_log_settings() {
        assert!(matches!(
            DebugService::new(Sink(Vec::new())).register(&mut Bus(false)),
            Err("name unavailable")
        ));
        let mut service = DebugService::new(Sink(Vec::new()))
            .register(&mut Bus(true))
            .expect("registered");
        for (i, (raw, urgency)) in [
            (0, Urgency::Low),
            (1, Urgency::Normal),
            (2, Urgency::Critical),
            (255, Urgency::Normal),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                service.emit_internal_notification("app", "title", "body", -1, raw),
                i as u32 + 1
            );
            assert_eq!(service.notifications.0[i], (urgency, -1));
        }
        assert!(!service.get_verbose_logs());
        assert!(service.set_verbose_logs(true));
        assert!(service.get_verbose_logs());
        assert_eq!(current_log_level(), LogLevel::Debug);
        assert!(service.set_verbose_logs(false));
        assert!(!service.get_verbose_logs());
        assert_eq!(current_log_level(), LogLevel::Info);
    }
}
