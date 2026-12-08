use wayland_client::{protocol::wl_output::WlOutput, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{Event, Mode, ZwlrOutputPowerV1},
};

super::global_group!(OutputPowerGlobals {
    manager: ZwlrOutputPowerManagerV1 => 1..=1, ZwlrOutputPowerManagerV1::destroy;
});

impl OutputPowerGlobals {
    pub fn set_mode<'a, S: Dispatch<ZwlrOutputPowerV1, ()> + 'static>(
        &self,
        outputs: impl IntoIterator<Item = &'a WlOutput>,
        on: bool,
        queue: &QueueHandle<S>,
    ) -> bool {
        let Some(manager) = self.manager.as_ref().filter(|manager| manager.is_alive()) else {
            return false;
        };
        let mut any = false;
        for output in outputs.into_iter().filter(|output| output.is_alive()) {
            let power = manager.get_output_power(output, queue, ());
            if power.is_alive() {
                power.set_mode(if on { Mode::On } else { Mode::Off });
                power.destroy();
                any = true;
            }
        }
        any
    }
}

impl<S: Dispatch<ZwlrOutputPowerV1, ()>> Dispatch<ZwlrOutputPowerV1, (), S> for OutputPowerGlobals {
    fn event(
        _: &mut S,
        _: &ZwlrOutputPowerV1,
        _: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
    }
}
