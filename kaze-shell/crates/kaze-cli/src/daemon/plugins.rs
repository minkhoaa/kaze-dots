use super::Daemon;
use kaze_core::plugin::{valid_id, PluginInfo, PluginStatus, PluginUi};
use kaze_core::{ShellAction, SystemEvent};
use kaze_ipc::IpcResponse;
use kaze_plugin_rt::{Command, Effect, Event, PluginStore};
use kaze_sys::{PluginJob, SysCommand};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

const REFRESH: &str = "plugins:refresh";

pub(super) struct Plugins {
    pub store: Option<PluginStore>,
    pub sender: calloop::channel::SyncSender<Event>,
    worker: Option<SyncSender<Command>>,
    refreshing: bool,
    pending_refresh: Option<Option<String>>,
    timers: BTreeMap<String, BTreeSet<String>>,
    jobs: BTreeMap<String, u64>,
    ticket: u64,
}

impl Plugins {
    pub fn new(store: Option<PluginStore>, sender: calloop::channel::SyncSender<Event>) -> Self {
        Self {
            store,
            sender,
            worker: None,
            refreshing: false,
            pending_refresh: None,
            timers: BTreeMap::new(),
            jobs: BTreeMap::new(),
            ticket: 0,
        }
    }

    fn queue_refresh(&mut self, reload: Option<String>) {
        if reload.is_some() || self.pending_refresh.is_none() {
            self.pending_refresh = Some(reload);
        }
    }
}

impl Daemon {
    pub(super) fn refresh_plugins(&mut self, reload: Option<String>) -> Result<(), String> {
        let store = self
            .plugins
            .store
            .clone()
            .ok_or("plugin state directory unavailable")?;
        self.cancel_named_timer(REFRESH);
        if self.plugins.refreshing {
            self.plugins.queue_refresh(reload);
            return Ok(());
        }
        let reload = reload.or_else(|| self.plugins.pending_refresh.take().flatten());
        if self.plugins.worker.is_none() {
            if let Some(event) = kaze_plugin_rt::snapshot_parked(
                &store,
                self.state.config.plugins.enabled,
                self.state.offline_mode,
            )? {
                self.accept_plugin_event(event);
                return Ok(());
            }
            self.plugins.worker = Some(kaze_plugin_rt::start(store, self.plugins.sender.clone())?);
        }
        let command = Command::Refresh {
            enabled: self.state.config.plugins.enabled,
            offline: self.state.offline_mode,
            reload,
        };
        use std::sync::mpsc::TrySendError;
        let Some(worker) = self.plugins.worker.as_ref() else {
            return Err("VM not started".into());
        };
        match worker.try_send(command) {
            Ok(()) => {
                self.plugins.refreshing = true;
                Ok(())
            }
            Err(TrySendError::Full(Command::Refresh { reload, .. })) => {
                self.plugins.queue_refresh(reload);
                self.schedule_plugin_refresh();
                Ok(())
            }
            Err(err) => {
                self.plugins.worker = None;
                Err(err.to_string())
            }
        }
    }

    pub(super) fn schedule_plugin_refresh(&mut self) {
        self.schedule_named_timer(REFRESH.into(), Duration::from_millis(55));
    }

    pub(super) fn plugin_command(&self, command: Command) -> Result<(), String> {
        self.plugins
            .worker
            .as_ref()
            .ok_or("no plugins are enabled")?
            .try_send(command)
            .map_err(|err| err.to_string())
    }

    pub(super) fn plugin_timer(&mut self, id: &str) {
        if id == REFRESH {
            let reload = self.plugins.pending_refresh.take().flatten();
            if let Err(error) = self.refresh_plugins(reload) {
                eprintln!("kaze-shell: plugins: {error}");
            }
        } else if let Some((plugin, name)) = id
            .strip_prefix("plugin:")
            .and_then(|value| value.split_once(':'))
        {
            if let Some(timers) = self.plugins.timers.get_mut(plugin) {
                timers.remove(name);
            }
            let _ = self.plugin_command(Command::Action {
                id: plugin.into(),
                action: format!("timer:{name}"),
                args: Vec::new(),
            });
        }
    }

    pub(super) fn cancel_plugin_jobs(&mut self, id: Option<String>) {
        if let Some(id) = &id {
            self.plugins.jobs.remove(id);
        } else {
            self.plugins.jobs.clear();
        }
        if let Some(sys) = &self.sys {
            sys.send(SysCommand::CancelPluginJobs(id));
        }
    }

    pub(super) fn plugin_job_done(&mut self, id: &str, ticket: u64, action: &str, response: &str) {
        if self.plugins.jobs.get(id) == Some(&ticket) {
            self.plugins.jobs.remove(id);
            let _ = self.plugin_command(Command::Action {
                id: id.into(),
                action: action.into(),
                args: vec![response.into()],
            });
        }
    }

    fn clean_plugin(&mut self, id: &str) {
        if let Some(timers) = self.plugins.timers.remove(id) {
            for name in timers {
                self.cancel_named_timer(&format!("plugin:{id}:{name}"));
            }
        }
        self.cancel_plugin_jobs(Some(id.into()));
    }

    fn effect(&mut self, id: &str, effect: Effect) {
        if !self.state.config.plugins.enabled || !self.state.plugin_ui.contains_key(id) {
            return;
        }
        match effect {
            Effect::Timer { name, millis } => {
                let timer = format!("plugin:{id}:{name}");
                let timers = self.plugins.timers.entry(id.into()).or_default();
                if let Some(ms) = millis {
                    if timers.len() < 4 || timers.contains(&name) {
                        timers.insert(name);
                        self.schedule_named_timer(timer, Duration::from_millis(ms));
                    }
                } else {
                    timers.remove(&name);
                    self.cancel_named_timer(&timer);
                }
            }
            Effect::Ipc(name) => {
                let action = match name.as_str() {
                    "theme-mode-toggle" => ShellAction::ThemeModeToggle,
                    "cc-toggle" => ShellAction::ToggleControlCenter,
                    "volume-mute" => ShellAction::AudioToggleMute,
                    "mic-mute" => ShellAction::AudioToggleMicMute,
                    "wallpaper-next" => {
                        self.invoke_extension_ipc("wallpaper-next", &[]);
                        return;
                    }
                    _ => return,
                };
                self.execute_actions(vec![action]);
            }
            Effect::Exec(program, args) => self.plugin_job(id, PluginJob::Exec(program, args)),
            Effect::Http(url) => self.plugin_job(id, PluginJob::Http(url)),
            Effect::State(..) => {}
        }
    }

    fn plugin_job(&mut self, id: &str, job: PluginJob) {
        if self.state.offline_mode
            || self.plugins.jobs.len() >= 4
            || self.plugins.jobs.contains_key(id)
        {
            return;
        }
        if let Some(sys) = &self.sys {
            self.plugins.ticket = self.plugins.ticket.wrapping_add(1);
            self.plugins.jobs.insert(id.into(), self.plugins.ticket);
            sys.send(SysCommand::PluginJob {
                id: id.into(),
                ticket: self.plugins.ticket,
                job,
            });
        }
    }

    pub(super) fn accept_plugin_event(&mut self, event: Event) {
        match event {
            Event::Snapshot {
                plugins,
                views,
                effects,
                cleanup,
                parked,
            } => {
                self.plugins.refreshing = false;
                if parked {
                    self.plugins.worker = None;
                }
                let reloaded = !cleanup.is_empty();
                for id in cleanup {
                    self.clean_plugin(&id);
                }
                let (previous, changed) = apply_snapshot_state(
                    &mut self.state.plugin_ui,
                    &mut self.state.plugin_info,
                    views,
                    plugins,
                );
                let failures: Vec<_> = self
                    .state
                    .plugin_info
                    .values()
                    .filter_map(|info| {
                        let PluginStatus::Faulted { reason } = &info.status else {
                            return None;
                        };
                        (previous.get(&info.id) != Some(info))
                            .then(|| (info.id.clone(), reason.clone()))
                    })
                    .collect();
                for (id, reason) in failures {
                    self.warn_plugin(id, reason);
                }
                for (id, effect) in effects {
                    self.effect(&id, effect);
                }
                if changed || reloaded {
                    self.dispatch_system_event(SystemEvent::PluginsChanged);
                }
                if let Some(reload) = self.plugins.pending_refresh.take() {
                    if let Err(error) = self.refresh_plugins(reload) {
                        eprintln!("kaze-shell: plugins: {error}");
                    }
                }
            }
            Event::Updated {
                info,
                view,
                effects,
            } => {
                let id = info.id.clone();
                let changed = self.state.plugin_ui.get(&id) != view.as_deref();
                if let Some(view) = view {
                    self.state.plugin_ui.insert(id.clone(), *view);
                } else {
                    self.state.plugin_ui.remove(&id);
                    self.clean_plugin(&id);
                }
                if let PluginStatus::Faulted { reason } = &info.status {
                    self.warn_plugin(id.clone(), reason.clone());
                }
                self.state.plugin_info.insert(id.clone(), info);
                for effect in effects {
                    self.effect(&id, effect);
                }
                if changed {
                    self.dispatch_system_event(SystemEvent::PluginsChanged);
                }
            }
            Event::Matches { id, query, items } => {
                if self.state.plugin_ui.contains_key(&id) {
                    self.dispatch_system_event(SystemEvent::PluginMatches { id, query, items });
                }
            }
            Event::Error(error) => {
                // Fail closed if the enabled source registry cannot be read.
                self.plugins.worker = None;
                self.plugins.refreshing = false;
                self.plugins.pending_refresh = None;
                let ids: Vec<_> = self.state.plugin_ui.keys().cloned().collect();
                for id in ids {
                    self.clean_plugin(&id);
                }
                self.state.plugin_ui.clear();
                for info in self.state.plugin_info.values_mut() {
                    info.status = PluginStatus::Faulted {
                        reason: error.clone(),
                    };
                }
                self.warn_plugin("manager".into(), error);
                self.dispatch_system_event(SystemEvent::PluginsChanged);
            }
        }
    }

    fn warn_plugin(&mut self, id: String, reason: String) {
        eprintln!("kaze-shell: plugin {id} faulted: {reason}");
        self.execute_actions(vec![ShellAction::SendNotification {
            app_name: "kaze-plugins".into(),
            summary: format!("Plugin {id} stopped"),
            body: reason,
            transient: true,
        }]);
    }

    pub(super) fn plugin_ipc(&mut self, cmd: &str, args: &[String]) -> IpcResponse {
        match cmd {
            "plugins-list" => IpcResponse::ok_data(
                "plugins",
                serde_json::json!(self.state.plugin_info.values().collect::<Vec<_>>()),
            ),
            "plugins-refresh" => self
                .refresh_plugins(None)
                .map_or_else(IpcResponse::err, |()| IpcResponse::ok("queued")),
            "plugins-reload" => match args {
                [id] if (id == "all" || self.state.plugin_info.contains_key(id))
                    && valid_id(id) =>
                {
                    self.refresh_plugins(Some(id.clone()))
                        .map_or_else(IpcResponse::err, |()| IpcResponse::ok("queued"))
                }
                _ => IpcResponse::err("usage: plugin reload <id|all>"),
            },
            "plugin" => match args {
                [id, action, args @ ..]
                    if self.state.plugin_ui.contains_key(id)
                        && action.len() <= 64
                        && args.len() <= 16
                        && args.iter().all(|arg| arg.len() <= 1024) =>
                {
                    self.plugin_command(Command::Action {
                        id: id.clone(),
                        action: action.clone(),
                        args: args.to_vec(),
                    })
                    .map_or_else(IpcResponse::err, |()| IpcResponse::ok("queued"))
                }
                _ => IpcResponse::err("usage: plugin <running-id> <action> [args...]"),
            },
            _ => IpcResponse::err("unknown plugin command"),
        }
    }
}

fn apply_snapshot_state(
    plugin_ui: &mut BTreeMap<String, PluginUi>,
    plugin_info: &mut BTreeMap<String, PluginInfo>,
    views: BTreeMap<String, PluginUi>,
    plugins: Vec<PluginInfo>,
) -> (BTreeMap<String, PluginInfo>, bool) {
    let ui_changed = *plugin_ui != views;
    *plugin_ui = views;
    let next_info: BTreeMap<_, _> = plugins
        .into_iter()
        .map(|plugin| (plugin.id.clone(), plugin))
        .collect();
    let previous = std::mem::replace(plugin_info, next_info);
    let info_changed = *plugin_info != previous;
    (previous, ui_changed || info_changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_core::plugin::PluginCard;

    #[test]
    fn pending_refresh_preserves_reload_and_clears_on_take() {
        let (tx, _rx) = calloop::channel::sync_channel(4);
        let mut plugins = Plugins::new(None, tx);

        plugins.queue_refresh(None);
        assert_eq!(plugins.pending_refresh, Some(None));

        // Explicit reload overrides queued plain refresh, and subsequent plain refresh keeps it.
        plugins.queue_refresh(Some("loop".into()));
        assert_eq!(plugins.pending_refresh, Some(Some("loop".into())));
        plugins.queue_refresh(None);
        assert_eq!(plugins.pending_refresh, Some(Some("loop".into())));

        assert_eq!(plugins.pending_refresh.take(), Some(Some("loop".into())));
        assert_eq!(plugins.pending_refresh, None);
    }

    #[test]
    fn snapshot_only_reports_changes_when_ui_or_info_differs() {
        let mut ui = BTreeMap::new();
        let mut info = BTreeMap::new();
        let sample_info = || PluginInfo {
            id: "sample".into(),
            version: "1.0".into(),
            status: PluginStatus::Disabled,
            extension_points: BTreeSet::new(),
            permissions: BTreeSet::new(),
            granted: BTreeSet::new(),
        };
        let sample_ui = || {
            BTreeMap::from([(
                "sample".into(),
                PluginUi {
                    bar: Some(PluginCard {
                        text: "ok".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )])
        };

        assert!(!apply_snapshot_state(&mut ui, &mut info, BTreeMap::new(), Vec::new()).1);
        assert!(apply_snapshot_state(&mut ui, &mut info, BTreeMap::new(), vec![sample_info()]).1);
        assert!(!apply_snapshot_state(&mut ui, &mut info, BTreeMap::new(), vec![sample_info()]).1);
        assert!(apply_snapshot_state(&mut ui, &mut info, sample_ui(), vec![sample_info()]).1);
        assert!(!apply_snapshot_state(&mut ui, &mut info, sample_ui(), vec![sample_info()]).1);
        assert!(apply_snapshot_state(&mut ui, &mut info, BTreeMap::new(), Vec::new()).1);
        assert!(!apply_snapshot_state(&mut ui, &mut info, BTreeMap::new(), Vec::new()).1);
    }
}
