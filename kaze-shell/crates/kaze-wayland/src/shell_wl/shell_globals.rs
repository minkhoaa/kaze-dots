use wayland_client::{protocol::wl_seat::WlSeat, Dispatch, Proxy, QueueHandle};
use wayland_protocols::{
    ext::{
        idle_notify::v1::client::{
            ext_idle_notification_v1::ExtIdleNotificationV1,
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
        session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    },
    wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
};
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;

super::global_group!(ShellGlobals {
    session_lock_manager: ExtSessionLockManagerV1 => 1..=1, ExtSessionLockManagerV1::destroy;
    idle_notifier: ExtIdleNotifierV1 => 1..=2, ExtIdleNotifierV1::destroy;
    idle_inhibit_manager: ZwpIdleInhibitManagerV1 => 1..=1, ZwpIdleInhibitManagerV1::destroy;
    gamma_control_manager: ZwlrGammaControlManagerV1 => 1..=1, ZwlrGammaControlManagerV1::destroy;
});

impl ShellGlobals {
    pub fn create_idle_notification<S, U>(
        &self,
        timeout_ms: u32,
        seat: &WlSeat,
        input_only: bool,
        queue: &QueueHandle<S>,
        data: U,
    ) -> Option<ExtIdleNotificationV1>
    where
        S: Dispatch<ExtIdleNotificationV1, U> + 'static,
        U: Send + Sync + 'static,
    {
        let notifier = self
            .idle_notifier
            .as_ref()
            .filter(|proxy| proxy.is_alive() && seat.is_alive())?;
        if input_only {
            (notifier.version() >= 2)
                .then(|| notifier.get_input_idle_notification(timeout_ms, seat, queue, data))
        } else {
            Some(notifier.get_idle_notification(timeout_ms, seat, queue, data))
        }
    }
}
