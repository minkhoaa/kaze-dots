#![deny(clippy::unwrap_used)]

mod tabs;

use kaze_core::design::{
    contrast_ratio, BackgroundRole, ColorRole, ElevationLevel, ForegroundRole, MotionTokens,
    TypeRole, TEXT_CONTRAST,
};
use kaze_core::{
    t, AppState, Color, DirtyFlags, HitTarget, I18nKey, IpcResult, KazeExtension, KeyboardMode,
    Layer, PaintCmd, PointerButton, Rect, ShellAction, ShellContext, Spring, SurfaceSpec,
    SystemEvent, TextAlign, TextInputOutcome, TextInputState,
};
use kaze_ui::primitives as paint;
use tabs::{
    render_audio_tab, render_bluetooth_tab, render_calendar_tab, render_home_tab,
    render_network_tab, render_notif_list, render_screentime_tab, render_sidebar,
    render_sysmon_tab, render_weather_tab, CcLayout, CcMotion, CcTab, PaletteTheme,
};

const SURFACE_ID: &str = "cc:main";
const NAMESPACE: &str = "kaze-cc";
const POWER_CONFIRM_TIMER: &str = "cc:power-confirm-reset";
const POWER_CONFIRM_MS: u64 = 4000;
const KEY_ESCAPE: u32 = 0xff1b;
const KEY_RETURN: u32 = 0xff0d;

#[cfg(test)]
use tabs::slider_bounds;

/// Multi-Tab Control Center (`kaze-cc`, `Layer::Overlay`):
/// Configurable sidebar (`full`, `compact`, `none`) across 9 sub-panels:
/// Home, Network (Wi-Fi APs + VPN), Bluetooth (strictly scoped discovery), Audio (Per-App
/// PipeWire Mixer), Sysmon (strictly scoped `/proc` subscriber), Weather, ScreenTime, Calendar,
/// and Notification History. Returns `Vec::new()` and stops discovery/sysmon when closed.
pub struct ControlCenterExtension {
    open: bool,
    output: Option<String>,
    active_tab: CcTab,
    calendar_month_offset: i32,
    plugin_panel: Option<String>,
    pending_power_confirm: Option<String>,
    wifi_prompt_ssid: Option<String>,
    wifi_password: TextInputState,
    bt_discovery_active: bool,
    sysmon_active: bool,
    cached_spec: Option<SurfaceSpec>,
    motion: CcMotion,
    hover: Option<HitTarget>,
    hover_fade: Spring,
}

impl Default for ControlCenterExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlCenterExtension {
    pub fn new() -> Self {
        Self {
            open: false,
            output: None,
            active_tab: CcTab::Home,
            calendar_month_offset: 0,
            plugin_panel: None,
            pending_power_confirm: None,
            wifi_prompt_ssid: None,
            wifi_password: TextInputState::new(true),
            bt_discovery_active: false,
            sysmon_active: false,
            cached_spec: None,
            motion: CcMotion::default(),
            hover: None,
            hover_fade: MotionTokens::DEFAULT.micro.spring(0.0, true),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn active_tab_name(&self) -> &'static str {
        self.active_tab.id_str()
    }

    fn sync_on_demand_services(&mut self, ctx: &mut ShellContext) {
        let want_bt =
            self.open && self.plugin_panel.is_none() && self.active_tab == CcTab::Bluetooth;
        if want_bt != self.bt_discovery_active {
            self.bt_discovery_active = want_bt;
            ctx.push_action(ShellAction::BluetoothSetDiscovery(want_bt));
        }

        let want_sysmon =
            self.open && self.plugin_panel.is_none() && self.active_tab == CcTab::Sysmon;
        if want_sysmon != self.sysmon_active {
            self.sysmon_active = want_sysmon;
            ctx.push_action(ShellAction::SetSysmonSubscriber {
                owner: "cc".to_string(),
                active: want_sysmon,
            });
        }
    }

    fn set_open(&mut self, open: bool, ctx: &mut ShellContext) -> DirtyFlags {
        if self.open == open {
            return DirtyFlags::NONE;
        }
        self.open = open;
        ctx.state.cc_open = open;
        if !open {
            self.output = None;
            self.calendar_month_offset = 0;
            self.pending_power_confirm = None;
            self.wifi_prompt_ssid = None;
            self.wifi_password.clear();
            ctx.push_action(ShellAction::CancelTimer {
                id: POWER_CONFIRM_TIMER.to_string(),
            });
            self.cached_spec = None;
            self.hover = None;
            self.hover_fade.snap(0.0);
        } else {
            if self.output.is_none() {
                self.output = ctx
                    .state
                    .focused_monitor
                    .as_ref()
                    .filter(|name| ctx.state.outputs.contains_key(*name))
                    .cloned();
            }
            self.refresh_calendar_tab(ctx);
            self.rebuild(ctx.state);
        }
        self.sync_on_demand_services(ctx);
        DirtyFlags::CC | DirtyFlags::LAYOUT
    }

    fn set_tab(&mut self, tab: CcTab, ctx: &mut ShellContext) -> DirtyFlags {
        if self.plugin_panel.take().is_none() && self.active_tab == tab {
            return DirtyFlags::NONE;
        }
        self.active_tab = tab;
        self.wifi_prompt_ssid = None;
        self.wifi_password.clear();
        self.sync_on_demand_services(ctx);
        if self.open {
            self.refresh_calendar_tab(ctx);
            self.rebuild(ctx.state);
            DirtyFlags::CC
        } else {
            DirtyFlags::NONE
        }
    }

    fn refresh_calendar_tab(&self, ctx: &mut ShellContext) {
        if self.plugin_panel.is_none()
            && self.active_tab == CcTab::Calendar
            && ctx.state.config.calendar.enabled
        {
            ctx.push_action(ShellAction::CalendarSyncNow);
        }
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.open {
            self.cached_spec = None;
            return;
        }
        self.motion
            .retarget(state, self.active_tab, self.cached_spec.is_none());
        let layout = CcLayout::new(state, self.output.as_deref());
        let palette = PaletteTheme::from_state(state, self.hover.as_ref(), self.hover_fade.value);
        let mut spec = build_cc_surface(state, layout, self, &palette);
        spec.output.clone_from(&self.output);
        append_plugin_cards(
            &mut spec,
            state,
            &palette,
            layout,
            self.active_tab,
            self.plugin_panel.as_deref(),
        );
        spec.height = layout.panel_height(spec.height);
        if self.plugin_panel.is_none() {
            render_sidebar(
                &mut spec.commands,
                &mut spec.hit_targets,
                layout,
                spec.height as f32,
                self.active_tab,
                &palette,
                self.motion.tab.value,
            );
        }
        spec.animating = self.motion.animating() || !self.hover_fade.is_settled();
        paint::draw_surface_frame(&mut spec, &state.design, ElevationLevel::Level1);
        self.cached_spec = Some(spec);
    }

    fn handle_slider(&self, target_id: &str, x: f32, ctx: &mut ShellContext) -> DirtyFlags {
        let (track_x, track_w) =
            CcLayout::new(ctx.state, self.output.as_deref()).slider_bounds(&ctx.state.design);
        let ratio = ((x - track_x) / track_w).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round() as u8;
        if target_id == "cc:slider:vol" {
            ctx.push_action(ShellAction::AudioSetVolume(pct));
        } else if target_id == "cc:slider:bright" {
            ctx.push_action(ShellAction::BacklightSet(pct.max(5)));
        } else if let Some(idx_str) = target_id.strip_prefix("cc:slider:stream:") {
            if let Ok(index) = idx_str.parse::<u32>() {
                ctx.push_action(ShellAction::AudioSetStreamVolume { index, pct });
            }
        }
        DirtyFlags::NONE
    }

    fn handle_click(
        &mut self,
        target_id: &str,
        button: PointerButton,
        ctx: &mut ShellContext,
    ) -> DirtyFlags {
        if button == PointerButton::Right {
            return self.set_open(false, ctx);
        }
        if button != PointerButton::Left {
            return DirtyFlags::NONE;
        }
        if target_id.starts_with("cc:slider:") {
            return DirtyFlags::NONE;
        }

        if let Some(id) = target_id.strip_prefix("cc:plugin:tab:") {
            if ctx
                .state
                .plugin_ui
                .get(id)
                .is_some_and(|view| view.panel.is_some())
            {
                self.plugin_panel = Some(id.into());
                self.sync_on_demand_services(ctx);
                self.rebuild(ctx.state);
                return DirtyFlags::CC;
            }
        }
        if let Some((kind, id)) = target_id
            .strip_prefix("cc:plugin:")
            .and_then(|target| target.split_once(':'))
        {
            if let Some(view) = ctx.state.plugin_ui.get(id) {
                let card = if kind == "panel" {
                    &view.panel
                } else {
                    &view.shortcut
                };
                if let Some(card) = card {
                    let action = if card.action.is_empty() {
                        kind.into()
                    } else {
                        card.action.clone()
                    };
                    ctx.push_action(ShellAction::PluginAction {
                        id: id.into(),
                        action,
                        args: Vec::new(),
                    });
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(tab_name) = target_id.strip_prefix("cc:tab:") {
            if let Some(tab) = CcTab::from_name(tab_name) {
                return self.set_tab(tab, ctx);
            }
            return DirtyFlags::NONE;
        }

        if let Some(ssid) = target_id.strip_prefix("cc:net:ap:") {
            let ap = ctx
                .state
                .network
                .access_points
                .iter()
                .find(|a| a.ssid == ssid)
                .cloned();
            if let Some(ap) = ap {
                if ap.saved || !ap.secured {
                    ctx.push_action(ShellAction::WifiConnect {
                        ssid: ap.ssid,
                        password: String::new(),
                    });
                } else {
                    self.wifi_prompt_ssid = Some(ap.ssid);
                    self.wifi_password.clear();
                    self.rebuild(ctx.state);
                    return DirtyFlags::CC;
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(ssid) = target_id.strip_prefix("cc:net:forget:") {
            ctx.push_action(ShellAction::WifiForget(ssid.to_string()));
            return DirtyFlags::NONE;
        }
        if let Some(uuid) = target_id.strip_prefix("cc:net:vpn:") {
            ctx.push_action(ShellAction::VpnToggle(uuid.to_string()));
            return DirtyFlags::NONE;
        }

        if let Some(idx_str) = target_id.strip_prefix("cc:bt:pair:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(dev) = ctx.state.bluetooth.devices.get(idx) {
                    ctx.push_action(ShellAction::BluetoothPair(dev.path.clone()));
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(idx_str) = target_id.strip_prefix("cc:bt:conn:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(dev) = ctx.state.bluetooth.devices.get(idx) {
                    if dev.connected {
                        ctx.push_action(ShellAction::BluetoothDisconnect(dev.path.clone()));
                    } else {
                        ctx.push_action(ShellAction::BluetoothConnect(dev.path.clone()));
                    }
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(idx_str) = target_id.strip_prefix("cc:bt:remove:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(dev) = ctx.state.bluetooth.devices.get(idx) {
                    ctx.push_action(ShellAction::BluetoothRemove(dev.path.clone()));
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(idx_str) = target_id.strip_prefix("cc:audio:stream_mute:") {
            if let Ok(idx) = idx_str.parse::<u32>() {
                let cur_muted = ctx
                    .state
                    .audio
                    .streams
                    .iter()
                    .find(|s| s.index == idx)
                    .is_some_and(|s| s.muted);
                ctx.push_action(ShellAction::AudioSetStreamMute {
                    index: idx,
                    muted: !cur_muted,
                });
            }
            return DirtyFlags::NONE;
        }
        if let Some(idx_str) = target_id.strip_prefix("cc:audio:sink:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(sink) = ctx.state.audio.sinks.get(idx) {
                    ctx.push_action(ShellAction::AudioSetDefaultSink(sink.name.clone()));
                }
            }
            return DirtyFlags::NONE;
        }
        if let Some(idx_str) = target_id.strip_prefix("cc:audio:source:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(src) = ctx.state.audio.sources.get(idx) {
                    ctx.push_action(ShellAction::AudioSetDefaultSource(src.name.clone()));
                }
            }
            return DirtyFlags::NONE;
        }

        match target_id {
            "cc:toggle:wifi" => {
                ctx.push_action(ShellAction::WifiToggle);
                DirtyFlags::NONE
            }
            "cc:net:scan" => {
                ctx.push_action(ShellAction::NetworkRequestScan);
                DirtyFlags::NONE
            }
            "cc:net:disconnect" => {
                ctx.push_action(ShellAction::WifiDisconnect);
                DirtyFlags::NONE
            }
            "cc:toggle:bt" => {
                ctx.push_action(ShellAction::BluetoothToggle);
                DirtyFlags::NONE
            }
            "cc:toggle:dnd" => {
                ctx.push_action(ShellAction::SetDnd(!ctx.state.dnd));
                DirtyFlags::NONE
            }
            "cc:toggle:nightlight" => {
                ctx.push_action(ShellAction::SetNightLight {
                    enabled: !ctx.state.nightlight_enabled,
                    temp_k: ctx.state.nightlight_temp_k,
                });
                DirtyFlags::NONE
            }
            "cc:toggle:caffeine" => {
                ctx.push_action(ShellAction::SetCaffeine(!ctx.state.caffeine_enabled));
                DirtyFlags::NONE
            }
            "cc:toggle:theme" => {
                ctx.push_action(ShellAction::ThemeModeToggle);
                DirtyFlags::NONE
            }
            "cc:mute" => {
                ctx.push_action(ShellAction::AudioToggleMute);
                DirtyFlags::NONE
            }
            "cc:audio:mic_mute" => {
                ctx.push_action(ShellAction::AudioToggleMicMute);
                DirtyFlags::NONE
            }
            "cc:op:layout" => {
                ctx.push_action(ShellAction::LayoutCycle);
                DirtyFlags::NONE
            }
            "cc:op:display" => {
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-display".to_string(),
                    args: vec!["--menu".to_string()],
                });
                self.set_open(false, ctx)
            }
            "cc:op:record" => {
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-record".to_string(),
                    args: vec!["--menu".to_string()],
                });
                self.set_open(false, ctx)
            }
            "cc:op:session" => {
                let dirty = self.set_open(false, ctx);
                ctx.push_action(ShellAction::InvokeCommand {
                    cmd: "session-menu-toggle".into(),
                    args: Vec::new(),
                });
                dirty
            }
            "cc:op:settings" => {
                ctx.push_action(ShellAction::SettingsOpen("control_center".to_string()));
                self.set_open(false, ctx)
            }
            "cc:media:prev" => {
                ctx.push_action(ShellAction::MediaCommand("prev".to_string()));
                DirtyFlags::NONE
            }
            "cc:media:play-pause" => {
                ctx.push_action(ShellAction::MediaCommand("play-pause".to_string()));
                DirtyFlags::NONE
            }
            "cc:media:next" => {
                ctx.push_action(ShellAction::MediaCommand("next".to_string()));
                DirtyFlags::NONE
            }
            "cc:weather:refresh" => {
                ctx.push_action(ShellAction::WeatherRefresh);
                DirtyFlags::NONE
            }
            "cc:screentime:reset" => {
                ctx.push_action(ShellAction::ScreenTimeReset);
                DirtyFlags::NONE
            }
            "cc:cal:sync" => {
                ctx.push_action(ShellAction::CalendarSyncNow);
                DirtyFlags::NONE
            }
            "cc:cal:prev" => {
                self.calendar_month_offset = self.calendar_month_offset.saturating_sub(1);
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            "cc:cal:next" => {
                self.calendar_month_offset = self.calendar_month_offset.saturating_add(1);
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            "cc:cal:today" => {
                self.calendar_month_offset = 0;
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            "cc:notif:clear" => {
                ctx.push_action(ShellAction::ClearNotifications);
                DirtyFlags::NONE
            }
            "cc:power:lock" => {
                ctx.push_action(ShellAction::SpawnCommand {
                    program: "kaze-session".to_string(),
                    args: vec!["lock".to_string()],
                });
                self.set_open(false, ctx)
            }
            "cc:power:suspend" | "cc:power:reboot" | "cc:power:poweroff" => {
                let action = target_id.trim_start_matches("cc:power:").to_string();
                if self.pending_power_confirm.as_deref() == Some(action.as_str()) {
                    self.pending_power_confirm = None;
                    ctx.push_action(ShellAction::CancelTimer {
                        id: POWER_CONFIRM_TIMER.to_string(),
                    });
                    ctx.push_action(ShellAction::SystemPower(action));
                    self.set_open(false, ctx)
                } else {
                    self.pending_power_confirm = Some(action);
                    ctx.push_action(ShellAction::ScheduleTimer {
                        id: POWER_CONFIRM_TIMER.to_string(),
                        after_ms: POWER_CONFIRM_MS,
                    });
                    self.rebuild(ctx.state);
                    DirtyFlags::CC
                }
            }
            other => {
                if let Some(id_str) = other.strip_prefix("cc:notif:dismiss:") {
                    if let Ok(id) = id_str.parse::<u32>() {
                        ctx.push_action(ShellAction::DismissHistoryNotification(id));
                    }
                }
                DirtyFlags::NONE
            }
        }
    }
}

impl KazeExtension for ControlCenterExtension {
    fn id(&self) -> &'static str {
        "cc"
    }

    fn on_init(&mut self, ctx: &mut ShellContext) {
        ctx.state.cc_open = false;
        self.active_tab =
            CcTab::from_name(&ctx.state.config.control_center.default_tab).unwrap_or(CcTab::Home);
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::FrameTick {
                surface_id,
                dt_secs,
            } if surface_id == SURFACE_ID && self.open => {
                self.motion.step(*dt_secs);
                self.hover_fade.step(*dt_secs);
                if self.hover_fade.value == 0.0 {
                    self.hover = None;
                }
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID && self.open =>
            {
                let next = self.cached_spec.as_ref().and_then(|s| {
                    s.hit_targets
                        .iter()
                        .find(|target| target.rect.contains(*x, *y))
                });
                if next == self.hover.as_ref() && self.hover_fade.target > 0.0 {
                    return DirtyFlags::NONE;
                }
                if let Some(next) = next {
                    if self.hover.as_ref() != Some(next) {
                        self.hover_fade.snap(0.0);
                        self.hover = Some(next.clone());
                    }
                    self.hover_fade.set_target(1.0);
                } else {
                    self.hover_fade.set_target(0.0);
                }
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            SystemEvent::PointerLeave { surface_id }
                if surface_id == SURFACE_ID && self.hover.is_some() =>
            {
                self.hover_fade.set_target(0.0);
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => self.handle_click(target_id, *button, ctx),
            SystemEvent::PointerClickAt {
                surface_id,
                target_id,
                button: PointerButton::Left,
                x,
                ..
            } if surface_id == SURFACE_ID && target_id.starts_with("cc:slider:") => {
                self.handle_slider(target_id, *x, ctx)
            }
            SystemEvent::PointerDrag {
                surface_id,
                target_id,
                x,
                ..
            } if surface_id == SURFACE_ID && target_id.starts_with("cc:slider:") => {
                self.handle_slider(target_id, *x, ctx)
            }
            SystemEvent::PointerScroll {
                surface_id,
                target_id,
                delta_y,
                modifiers,
            } if surface_id == SURFACE_ID && target_id.starts_with("cc:slider:") => {
                let mag = if modifiers.shift { 1 } else { 5 };
                let step = if *delta_y < 0.0 { mag } else { -mag };
                if target_id == "cc:slider:vol" {
                    ctx.push_action(ShellAction::AudioStepVolume(step));
                } else if target_id == "cc:slider:bright" {
                    ctx.push_action(ShellAction::BacklightStep(step));
                }
                DirtyFlags::NONE
            }
            SystemEvent::KeyInput { surface_id, key } if surface_id == SURFACE_ID => {
                if !key.pressed {
                    return DirtyFlags::NONE;
                }
                if key.keysym == KEY_ESCAPE {
                    if self.wifi_prompt_ssid.is_some() {
                        self.wifi_prompt_ssid = None;
                        self.wifi_password.clear();
                        self.rebuild(ctx.state);
                        return DirtyFlags::CC;
                    }
                    return self.set_open(false, ctx);
                }
                if let Some(ssid) = self.wifi_prompt_ssid.clone() {
                    if key.keysym == KEY_RETURN {
                        let pw = self.wifi_password.text.clone();
                        self.wifi_prompt_ssid = None;
                        self.wifi_password.clear();
                        ctx.push_action(ShellAction::WifiConnect { ssid, password: pw });
                        self.rebuild(ctx.state);
                        return DirtyFlags::CC;
                    }
                    if matches!(
                        self.wifi_password
                            .handle_key(key, &ctx.state.config.input.keybinds),
                        TextInputOutcome::Changed
                    ) {
                        self.rebuild(ctx.state);
                        return DirtyFlags::CC;
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::ImeInput { surface_id, ime } if surface_id == SURFACE_ID => {
                if self.wifi_prompt_ssid.is_some() && self.wifi_password.handle_ime(ime) {
                    self.rebuild(ctx.state);
                    DirtyFlags::CC
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.set_open(false, ctx)
            }
            SystemEvent::OutputRemoved { name } if self.output.as_ref() == Some(name) => {
                self.set_open(false, ctx)
            }
            SystemEvent::SessionLockRequested | SystemEvent::LockWorkerCommitted => {
                self.set_open(false, ctx)
            }
            SystemEvent::TimerFired { id } if id == POWER_CONFIRM_TIMER => {
                if self.pending_power_confirm.take().is_some() && self.open {
                    self.rebuild(ctx.state);
                    DirtyFlags::CC
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::PluginsChanged => {
                if self.plugin_panel.as_ref().is_some_and(|id| {
                    ctx.state
                        .plugin_ui
                        .get(id)
                        .is_none_or(|view| view.panel.is_none())
                }) {
                    self.plugin_panel = None;
                }
                self.sync_on_demand_services(ctx);
                self.rebuild(ctx.state);
                if self.open {
                    DirtyFlags::CC
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::ScreenTimeUpdated(_)
            | SystemEvent::WindowsUpdated { .. }
            | SystemEvent::ClockTick(_)
            | SystemEvent::IdleTimeout { .. }
            | SystemEvent::IdleResumed { .. }
            | SystemEvent::LockWorkerExited
                if self.open && self.active_tab == CcTab::ScreenTime =>
            {
                self.rebuild(ctx.state);
                DirtyFlags::CC
            }
            SystemEvent::NetworkChanged(_)
            | SystemEvent::BluetoothChanged(_)
            | SystemEvent::AudioChanged { .. }
            | SystemEvent::BacklightChanged { .. }
            | SystemEvent::BatteryChanged(_)
            | SystemEvent::MediaChanged(_)
            | SystemEvent::DndChanged(_)
            | SystemEvent::NightLightChanged { .. }
            | SystemEvent::CaffeineChanged(_)
            | SystemEvent::NotificationReceived(_)
            | SystemEvent::NotificationDismissHistory { .. }
            | SystemEvent::NotificationClearAll
            | SystemEvent::NotificationsCountChanged(_)
            | SystemEvent::SysmonUpdated(_)
            | SystemEvent::WeatherUpdated(_)
            | SystemEvent::CalendarUpdated(_)
            | SystemEvent::UserAccountChanged(_)
            | SystemEvent::LayoutPresetChanged(_)
            | SystemEvent::OutputAdded(_)
            | SystemEvent::OutputUpdated(_)
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::ConfigReloaded => {
                if self.open {
                    self.rebuild(ctx.state);
                    DirtyFlags::CC
                } else {
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "cc-toggle" => {
                let next = !self.open;
                let dirty = self.set_open(next, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: if next {
                        "opened".into()
                    } else {
                        "closed".into()
                    },
                    dirty,
                }
            }
            "cc-open" => {
                let mut dirty = DirtyFlags::NONE;
                let output = args
                    .get(1)
                    .filter(|name| ctx.state.outputs.contains_key(*name))
                    .or(self.output.as_ref())
                    .cloned();
                if let Some(tab_arg) = args.first() {
                    let Some(tab) = CcTab::from_name(tab_arg) else {
                        return IpcResult::Handled {
                            ok: false,
                            message: format!("unknown Control Center tab '{tab_arg}'"),
                            dirty,
                        };
                    };
                    dirty |= self.set_tab(tab, ctx);
                }
                if self.output != output {
                    self.output = output;
                    self.rebuild(ctx.state);
                    dirty |= DirtyFlags::CC;
                }
                dirty |= self.set_open(true, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: format!("opened tab={}", self.active_tab.id_str()),
                    dirty,
                }
            }
            "cc-close" => {
                let dirty = self.set_open(false, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: "closed".into(),
                    dirty,
                }
            }
            "cc-tab" => {
                let Some(tab) = args.first().and_then(|s| CcTab::from_name(s)) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: cc-tab <home|network|bluetooth|audio|sysmon|weather|screentime|calendar|notifications>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                let dirty = self.set_tab(tab, ctx);
                IpcResult::Handled {
                    ok: true,
                    message: format!("tab={}", tab.id_str()),
                    dirty,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.clone().into_iter().collect()
    }
}

fn append_plugin_cards(
    spec: &mut SurfaceSpec,
    state: &AppState,
    palette: &PaletteTheme<'_>,
    layout: CcLayout,
    tab: CcTab,
    selected: Option<&str>,
) {
    let x = layout.content_x();
    let w = layout.content_width();
    let mut y = spec.height as f32;
    if let Some((id, card)) =
        selected.and_then(|id| Some((id, state.plugin_ui.get(id)?.panel.as_ref()?)))
    {
        spec.commands.clear();
        spec.hit_targets.clear();
        y = 16.0;
        append_plugin_row(
            spec,
            palette,
            Rect::new(x, y, w, 36.0),
            "Home".into(),
            "cc:tab:home".into(),
            None,
        );
        y += 44.0;
        append_plugin_row(
            spec,
            palette,
            Rect::new(x, y, w, 60.0),
            card.text.clone(),
            format!("cc:plugin:panel:{id}"),
            Some(&card.color),
        );
        y += 68.0;
    } else if tab == CcTab::Home {
        for (id, view) in state.plugin_ui.iter().take(6) {
            if let Some(card) = &view.shortcut {
                append_plugin_row(
                    spec,
                    palette,
                    Rect::new(x, y, w, 30.0),
                    card.text.clone(),
                    format!("cc:plugin:shortcut:{id}"),
                    Some(&card.color),
                );
                y += 36.0;
            }
        }
    }
    for (id, _) in state
        .plugin_ui
        .iter()
        .filter(|(_, view)| view.panel.is_some())
        .take(6)
    {
        append_plugin_row(
            spec,
            palette,
            Rect::new(x, y, w, 30.0),
            format!("+ {id}"),
            format!("cc:plugin:tab:{id}"),
            None,
        );
        y += 36.0;
    }
    spec.height = y.ceil() as u32;
}

fn append_plugin_row(
    spec: &mut SurfaceSpec,
    palette: &PaletteTheme<'_>,
    rect: Rect,
    text: String,
    id: String,
    color: Option<&str>,
) {
    let tokens = palette.design;
    let frame = spec.commands.len();
    paint::draw_card(
        &mut spec.commands,
        tokens,
        rect,
        tokens.geometry.card_radius.0,
    );
    palette.hover_frame(&mut spec.commands, &id, frame);
    let background = tokens.color(ColorRole::Background(BackgroundRole::Card));
    let default = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let preferred = color.map(|value| Color::from_hex_or(value, default));
    let ink = preferred
        .filter(|color| contrast_ratio(*color, background) >= TEXT_CONTRAST)
        .unwrap_or(default);
    paint::draw_text(
        &mut spec.commands,
        tokens,
        rect,
        text,
        ink,
        TypeRole::BodyMd,
        TextAlign::Center,
        2,
    );
    spec.hit_targets.push(kaze_core::HitTarget { rect, id });
}

fn build_cc_surface(
    state: &AppState,
    layout: CcLayout,
    cc: &ControlCenterExtension,
    pal: &PaletteTheme<'_>,
) -> SurfaceSpec {
    let active_tab = cc.active_tab;
    let radius = state.design.geometry.panel_radius.0;
    let total_w = layout.width;
    let sb_w = layout.sidebar;
    let x0 = layout.content_x();
    let inner_w = layout.content_width();

    let mut commands = Vec::with_capacity(96);
    let mut hit_targets = Vec::with_capacity(40);

    let mut y = layout.inset;
    draw_account_avatar(&mut commands, state, Rect::new(x0, y, 20.0, 20.0));
    let header_left = format!(
        "{} - {}",
        t(I18nKey::ControlCenterTitle),
        CcTab::ALL
            .iter()
            .find(|(tab, _, _)| *tab == active_tab)
            .map_or("", |(_, label, _)| t(*label)),
    );
    paint::draw_text(
        &mut commands,
        &state.design,
        Rect::new(x0 + 28.0, y, (inner_w - 116.0).max(1.0), 28.0),
        header_left,
        pal.on_surface,
        TypeRole::TitleLg,
        TextAlign::Left,
        1,
    );
    let header_right = if state.battery.present {
        format!(
            "{} / {}%",
            state.clock.format_hh_mm(),
            state.battery.percentage
        )
    } else {
        state.clock.format_hh_mm()
    };
    paint::draw_text(
        &mut commands,
        &state.design,
        Rect::new(total_w - layout.inset - 86.0, y, 86.0, 28.0),
        header_right,
        pal.on_surface,
        TypeRole::MonoTabular,
        TextAlign::Right,
        1,
    );
    y += 34.0;

    let end_y = match active_tab {
        CcTab::Home => render_home_tab(
            &mut commands,
            &mut hit_targets,
            state,
            pal,
            cc.pending_power_confirm.as_deref(),
            &cc.motion,
            layout,
            y,
        ),
        CcTab::Network => render_network_tab(
            &mut commands,
            &mut hit_targets,
            state,
            pal,
            cc.wifi_prompt_ssid.as_deref(),
            &cc.wifi_password,
            x0,
            inner_w,
            y,
        ),
        CcTab::Bluetooth => {
            render_bluetooth_tab(&mut commands, &mut hit_targets, state, pal, x0, inner_w, y)
        }
        CcTab::Audio => render_audio_tab(
            &mut commands,
            &mut hit_targets,
            state,
            pal,
            layout,
            cc.motion.volume.value,
            y,
        ),
        CcTab::Sysmon => render_sysmon_tab(&mut commands, state, pal, x0, inner_w, y),
        CcTab::Weather => {
            render_weather_tab(&mut commands, &mut hit_targets, state, pal, x0, inner_w, y)
        }
        CcTab::ScreenTime => {
            render_screentime_tab(&mut commands, &mut hit_targets, state, pal, x0, inner_w, y)
        }
        CcTab::Calendar => render_calendar_tab(
            &mut commands,
            &mut hit_targets,
            state,
            pal,
            cc.calendar_month_offset,
            Rect::new(x0, y, inner_w, 0.0),
        ),
        CcTab::Notifications => render_notif_list(
            &mut commands,
            &mut hit_targets,
            state,
            pal,
            x0,
            inner_w,
            y,
            8,
        ),
    };

    let min_sidebar_h = if sb_w > 0.0 { 330.0 } else { 200.0 };
    let total_h = (end_y + layout.inset).max(min_sidebar_h).ceil() as u32;

    let (anchor, margin) = kaze_core::bar_anchored_placement(
        state.primary_bar_edge(),
        kaze_core::BarPopoverAlign::End,
        kaze_core::design::POPOVER_GAP,
        kaze_core::design::EDGE_MARGIN,
    );

    SurfaceSpec {
        id: SURFACE_ID.to_string(),
        namespace: NAMESPACE.to_string(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor,
        exclusive_zone: 0,
        width: total_w as u32,
        height: total_h,
        margin,
        corner_radius: radius,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: None,
        track_pointer_motion: true,
    }
}

fn draw_account_avatar(commands: &mut Vec<PaintCmd>, state: &AppState, rect: Rect) {
    let image = state
        .user_account
        .avatar
        .as_ref()
        .map(|(width, height, pixels)| PaintCmd::Image {
            rect,
            width: *width,
            height: *height,
            rgba_premul: pixels.clone(),
        });
    paint::draw_avatar(
        commands,
        &state.design,
        rect,
        image,
        &state.user_account.initials,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::surface::DesignPaint;
    use kaze_core::{
        AudioStreamInfo, Config, KeyEvent, KeyModifiers, LayoutPreset, NotificationItem,
        NotificationUrgency,
    };

    #[test]
    fn hover_keeps_the_painted_contour_for_cards_and_compact_buttons() {
        for (preset, card, compact) in [
            (LayoutPreset::Island, 12.0, 4.0),
            (LayoutPreset::Zentui, 12.0, 4.0),
            (LayoutPreset::Swiss, 0.0, 0.0),
        ] {
            let mut config = Config::default();
            config.layout.preset = preset;
            let mut state = AppState::new(config);
            let mut extension = ControlCenterExtension::new();
            extension.on_ipc("cc-open", &[], &mut ShellContext::new(&mut state));
            for (id, radius) in [("cc:toggle:wifi", card), ("cc:op:settings", compact)] {
                extension.hover = None;
                extension.hover_fade.snap(0.0);
                extension.rebuild(&state);
                let specs = extension.surfaces();
                let target = specs[0]
                    .hit_targets
                    .iter()
                    .find(|target| target.id == id)
                    .expect("native target");
                extension.on_event(
                    &SystemEvent::PointerEnter {
                        surface_id: SURFACE_ID.into(),
                        x: target.rect.x + target.rect.w * 0.5,
                        y: target.rect.y + target.rect.h * 0.5,
                    },
                    &mut ShellContext::new(&mut state),
                );
                extension.hover_fade.snap(1.0);
                extension.rebuild(&state);

                let expected = kaze_core::CornerRadii::uniform(radius);
                let commands = &extension.surfaces()[0].commands;
                assert_eq!(commands.len(), specs[0].commands.len() + 1);
                assert!(commands.windows(2).any(|frames| matches!(
                    frames,
                    [
                        PaintCmd::Design(DesignPaint::Frame { rect: backing, radii, .. }),
                        PaintCmd::Design(DesignPaint::Frame { rect, radii: hover, fill, .. }),
                    ] if backing == rect && *radii == expected && *hover == expected && (1..255).contains(&fill.a)
                )));
            }
        }
    }

    #[test]
    fn sidebar_defaults_and_explicit_width_fit_the_target_output() {
        let mut config = Config::default();
        config.layout.preset = LayoutPreset::Island;
        config.control_center.width = None;
        let mut state = AppState::new(config);
        for (mode, width) in [("full", 600.0), ("compact", 504.0), ("none", 456.0)] {
            state.config.control_center.sidebar_mode = mode.into();
            let layout = CcLayout::new(&state, None);
            assert_eq!(layout.width, width);
            assert_eq!(layout.content_width(), 424.0);
        }

        let mut extension = ControlCenterExtension::new();
        state.config.control_center.sidebar_mode = "full".into();
        extension.on_ipc("cc-open", &[], &mut ShellContext::new(&mut state));
        assert_eq!(extension.surfaces()[0].width, 600);
        assert_eq!(extension.surfaces()[0].height, 560);

        state.config.control_center.sidebar_mode = "full".into();
        state.config.control_center.width = Some(480);
        assert_eq!(CcLayout::new(&state, None).width, 480.0);
        state.outputs.insert(
            "narrow".into(),
            kaze_core::OutputInfo::new("narrow", 410, 360, 1),
        );
        let layout = CcLayout::new(&state, Some("narrow"));
        assert_eq!(layout.width, 386.0);
        assert_eq!(layout.panel_height(560), 298);
        assert_eq!(layout.content_width(), 306.0);
        let (x, width) = layout.slider_bounds(&state.design);
        assert!(x > layout.content_x() && x + width < layout.width);
    }

    #[test]
    fn account_refresh_rebuilds_avatar_and_initials() {
        let mut state = AppState::new(Config::default());
        let mut ext = ControlCenterExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("cc-open", &[], &mut ctx);
        ctx.state.user_account.avatar = Some((1, 1, vec![0, 0, 255, 255].into()));
        let event = SystemEvent::UserAccountChanged(ctx.state.user_account.clone());
        assert!(!ext.on_event(&event, &mut ctx).is_empty());
        assert!(ext.surfaces()[0].commands.iter().any(|cmd| matches!(cmd, PaintCmd::Image { rgba_premul, .. } if rgba_premul.as_ref() == [0, 0, 255, 255])));
        ctx.state.user_account.avatar = None;
        ctx.state.user_account.initials = "AB".into();
        let event = SystemEvent::UserAccountChanged(ctx.state.user_account.clone());
        ext.on_event(&event, &mut ctx);
        assert!(ext.surfaces()[0].commands.iter().any(
            |cmd| matches!(cmd, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "AB")
        ));
    }

    #[test]
    fn cc_open_screen_selects_screen_time_and_releases_sysmon() {
        let mut state = AppState::new(Config::default());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = ControlCenterExtension::new();
        ext.on_ipc("cc-open", &["sysmon".into()], &mut ctx);
        ctx.actions.clear();
        let result = ext.on_ipc("cc-open", &["screen".into()], &mut ctx);
        assert!(matches!(result, IpcResult::Handled { ok: true, .. }));
        assert_eq!(ext.active_tab_name(), "screentime");
        assert!(ctx.actions.contains(&ShellAction::SetSysmonSubscriber {
            owner: "cc".into(),
            active: false
        }));
        assert!(ext.surfaces()[0]
            .hit_targets
            .iter()
            .any(|target| target.id == "cc:screentime:reset"));
    }

    #[test]
    fn opening_calendar_requests_a_refresh_once() {
        let mut state = AppState::new(Config::default());
        state.config.calendar.enabled = true;
        for name in ["Virtual-1", "Virtual-2"] {
            state.outputs.insert(
                name.into(),
                kaze_core::OutputInfo {
                    name: name.into(),
                    ..Default::default()
                },
            );
        }
        state.focused_monitor = Some("Virtual-2".into());
        let mut ctx = ShellContext::new(&mut state);
        let mut ext = ControlCenterExtension::new();
        ext.on_ipc(
            "cc-open",
            &["calendar".into(), "Virtual-1".into()],
            &mut ctx,
        );
        assert_eq!(ext.surfaces()[0].output.as_deref(), Some("Virtual-1"));
        assert_eq!(ext.surfaces()[0].layer, Layer::Overlay);
        assert_eq!(
            ctx.actions
                .iter()
                .filter(|action| **action == ShellAction::CalendarSyncNow)
                .count(),
            1
        );
        ext.on_event(
            &SystemEvent::KeyInput {
                surface_id: SURFACE_ID.into(),
                key: kaze_core::KeyEvent {
                    keysym: KEY_ESCAPE,
                    utf8: None,
                    modifiers: Default::default(),
                    pressed: true,
                },
            },
            &mut ctx,
        );
        assert!(!ctx.state.cc_open);
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn calendar_uses_english_with_a_legacy_locale_setting() {
        let config = Config::parse_toml("[general]\nlocale = 'vi'").expect("legacy config");
        let mut state = AppState::new(config);
        let mut ext = ControlCenterExtension::new();
        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("cc-open", &["calendar".into()], &mut ctx);
        assert!(ext.surfaces()[0]
            .commands
            .iter()
            .any(|command| matches!(command, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "Mon")));
    }

    #[test]
    fn cc_toggle_creates_and_destroys_surface_cleanly() {
        let mut state = AppState::new(Config::default());
        let mut ext = ControlCenterExtension::new();
        assert!(ext.surfaces().is_empty());

        {
            let mut ctx = ShellContext::new(&mut state);
            let res = ext.on_ipc("cc-toggle", &[], &mut ctx);
            assert!(matches!(res, IpcResult::Handled { ok: true, .. }));
        }
        assert!(state.cc_open);
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].namespace, "kaze-cc");
        assert_eq!(specs[0].layer, Layer::Overlay);

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: KeyEvent {
                        keysym: KEY_ESCAPE,
                        utf8: None,
                        modifiers: KeyModifiers::default(),
                        pressed: true,
                    },
                },
                &mut ctx,
            );
        }
        assert!(!state.cc_open);
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn toggles_sliders_and_power_two_step_confirm_emit_expected_actions() {
        let mut state = AppState::new(Config::default());
        state.backlight.present = true;
        state.backlight.percentage = 60;
        let mut ext = ControlCenterExtension::new();

        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("cc-open", &[], &mut ctx);

            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:toggle:caffeine".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert!(ctx.actions.contains(&ShellAction::SetCaffeine(true)));

            ctx.actions.clear();
            let (tx, tw) = slider_bounds(ctx.state);
            ext.on_event(
                &SystemEvent::PointerDrag {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:slider:vol".into(),
                    x: tx + tw * 0.5,
                    y: 170.0,
                },
                &mut ctx,
            );
            assert_eq!(ctx.actions, vec![ShellAction::AudioSetVolume(50)]);

            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:power:reboot".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert!(!ctx
                .actions
                .iter()
                .any(|a| matches!(a, ShellAction::SystemPower(_))));

            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerClick {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:power:reboot".into(),
                    button: PointerButton::Left,
                },
                &mut ctx,
            );
            assert!(ctx
                .actions
                .contains(&ShellAction::SystemPower("reboot".into())));

            ctx.actions.clear();
            ext.on_event(
                &SystemEvent::PointerScroll {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:slider:vol".into(),
                    delta_y: -1.0,
                    modifiers: KeyModifiers::default(),
                },
                &mut ctx,
            );
            ext.on_event(
                &SystemEvent::PointerScroll {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:slider:bright".into(),
                    delta_y: 1.0,
                    modifiers: KeyModifiers {
                        shift: true,
                        ..KeyModifiers::default()
                    },
                },
                &mut ctx,
            );
            assert_eq!(
                ctx.actions,
                vec![
                    ShellAction::AudioStepVolume(5),
                    ShellAction::BacklightStep(-1),
                ]
            );
        }
        assert!(ext.surfaces().is_empty());
    }

    #[test]
    fn hides_brightness_slider_without_backlight_and_shows_notif_history() {
        let mut state = AppState::new(Config::default());
        state.backlight.present = false;
        state.notification_history.push(NotificationItem {
            id: 42,
            app_name: "kaze".into(),
            summary: "Th\u{f4}ng b\u{e1}o m\u{1edb}i \u{1f514}".into(),
            body: "Xin ch\u{e0}o".into(),
            app_icon: String::new(),
            urgency: NotificationUrgency::Normal,
            actions: Vec::new(),
            expire_timeout_ms: -1,
            resident: false,
            transient: false,
            sync_tag: None,
            timestamp_epoch_secs: 0,
            progress_value: None,
        });
        let mut ext = ControlCenterExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("cc-open", &[], &mut ctx);
        }
        let spec = &ext.surfaces()[0];
        assert!(!spec.hit_targets.iter().any(|t| t.id == "cc:slider:bright"));
        assert!(spec
            .hit_targets
            .iter()
            .any(|t| t.id == "cc:notif:dismiss:42"));
    }

    #[test]
    fn secured_wifi_uses_a_material_lock_without_changing_the_ssid() {
        let mut state = AppState::new(Config::default());
        state
            .network
            .access_points
            .push(kaze_core::state::WifiApInfo {
                ssid: "Caf\u{e9}".into(),
                strength: 75,
                secured: true,
                ..Default::default()
            });
        let mut ext = ControlCenterExtension::new();
        ext.on_ipc(
            "cc-open",
            &["network".into()],
            &mut ShellContext::new(&mut state),
        );
        let surfaces = ext.surfaces();
        let spec = &surfaces[0];
        assert!(spec.commands.iter().any(|cmd| matches!(
            cmd,
            PaintCmd::Design(DesignPaint::Icon {
                kind: kaze_core::IconKind::Lock,
                ..
            })
        )));
        assert!(spec
            .commands
            .iter()
            .any(|cmd| matches!(cmd, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "Caf\u{e9} (75%)")));
        assert!(spec
            .hit_targets
            .iter()
            .any(|target| target.id == "cc:net:ap:Caf\u{e9}"));
    }

    #[test]
    fn multi_tab_bluetooth_discovery_sysmon_dormant_and_per_app_mixer() {
        let mut state = AppState::new(Config::default());
        state.audio.streams.push(AudioStreamInfo {
            index: 7,
            app_name: "Firefox".into(),
            media_name: "Video".into(),
            volume_pct: 80,
            muted: false,
            corked: false,
        });
        let mut ext = ControlCenterExtension::new();
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("cc-open", &["bluetooth".into()], &mut ctx);
            assert!(ctx
                .actions
                .contains(&ShellAction::BluetoothSetDiscovery(true)));

            // Switching to sysmon MUST stop Bluetooth discovery and subscribe sysmon
            ctx.actions.clear();
            ext.on_ipc("cc-tab", &["sysmon".into()], &mut ctx);
            assert!(ctx
                .actions
                .contains(&ShellAction::BluetoothSetDiscovery(false)));
            assert!(ctx.actions.contains(&ShellAction::SetSysmonSubscriber {
                owner: "cc".into(),
                active: true,
            }));

            // Closing MUST drop sysmon subscription
            ctx.actions.clear();
            ext.on_ipc("cc-close", &[], &mut ctx);
            assert!(ctx.actions.contains(&ShellAction::SetSysmonSubscriber {
                owner: "cc".into(),
                active: false,
            }));
            assert!(ext.surfaces().is_empty());

            // Audio tab per-app mixer slider adjusts stream index 7
            ctx.actions.clear();
            ext.on_ipc("cc-open", &["audio".into()], &mut ctx);
            let (tx, tw) = slider_bounds(ctx.state);
            ext.on_event(
                &SystemEvent::PointerDrag {
                    surface_id: SURFACE_ID.into(),
                    target_id: "cc:slider:stream:7".into(),
                    x: tx + tw * 0.25,
                    y: 120.0,
                },
                &mut ctx,
            );
            assert!(ctx
                .actions
                .contains(&ShellAction::AudioSetStreamVolume { index: 7, pct: 25 }));

            // Output & Input device switching works cleanly
            ctx.state.audio.sinks.push(kaze_core::AudioDeviceInfo {
                index: 1,
                name: "alsa_out_1".into(),
                description: "Speakers".into(),
                volume_pct: 70,
                muted: false,
                is_default: false,
            });
            ctx.state.audio.sources.push(kaze_core::AudioDeviceInfo {
                index: 2,
                name: "alsa_in_1".into(),
                description: "Built-in Mic".into(),
                volume_pct: 80,
                muted: false,
                is_default: true,
            });
            ext.rebuild(ctx.state);
            let audio_spec = &ext.surfaces()[0];
            assert!(audio_spec
                .hit_targets
                .iter()
                .any(|h| h.id == "cc:audio:sink:0"));
            assert!(audio_spec
                .hit_targets
                .iter()
                .any(|h| h.id == "cc:audio:source:0"));
            assert!(audio_spec
                .hit_targets
                .iter()
                .any(|h| h.id == "cc:audio:mic_mute"));
            ext.handle_click("cc:audio:sink:0", PointerButton::Left, &mut ctx);
            assert!(ctx
                .actions
                .contains(&ShellAction::AudioSetDefaultSink("alsa_out_1".into())));

            // Calendar tab renders Mon..Sun grid and `< >` month navigation
            ext.on_ipc("cc-open", &["calendar".into()], &mut ctx);
            let cal_spec = &ext.surfaces()[0];
            assert!(cal_spec.commands.iter().any(
                |c| matches!(c, PaintCmd::Design(DesignPaint::Text { text, .. }) if text == "Mon")
            ));
            assert!(cal_spec.hit_targets.iter().any(|h| h.id == "cc:cal:prev"));
            assert!(cal_spec.hit_targets.iter().any(|h| h.id == "cc:cal:next"));
            ext.handle_click("cc:cal:next", PointerButton::Left, &mut ctx);
            assert_eq!(ext.calendar_month_offset, 1);
            ext.handle_click("cc:cal:today", PointerButton::Left, &mut ctx);
            assert_eq!(ext.calendar_month_offset, 0);
        }
    }

    #[test]
    fn cc_margin_stays_close_to_bar_on_all_presets() {
        use kaze_core::design::{EDGE_MARGIN, POPOVER_GAP};
        use kaze_core::Anchor;

        for (preset, expected_anchor, expected_perp) in [
            (
                LayoutPreset::Island,
                Anchor::TOP | Anchor::RIGHT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Zentui,
                Anchor::BOTTOM | Anchor::LEFT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Swiss,
                Anchor::TOP | Anchor::RIGHT,
                POPOVER_GAP,
            ),
            (
                LayoutPreset::Ghost,
                Anchor::TOP | Anchor::RIGHT,
                EDGE_MARGIN,
            ),
        ] {
            let mut config = Config::default();
            config.layout.preset = preset;
            let mut state = AppState::new(config);
            let mut ext = ControlCenterExtension::new();
            ext.on_ipc("cc-open", &[], &mut ShellContext::new(&mut state));
            let spec = &ext.surfaces()[0];
            assert_eq!(spec.exclusive_zone, 0);
            assert_eq!(spec.anchor, expected_anchor);
            let perp = if expected_anchor.contains(Anchor::LEFT) {
                spec.margin.left
            } else {
                spec.margin.top
            };
            assert_eq!(perp, expected_perp);
            assert!(perp <= 12);
        }
    }
}
