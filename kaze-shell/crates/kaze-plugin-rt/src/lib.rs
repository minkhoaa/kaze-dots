#![deny(clippy::unwrap_used)]

mod store;
mod vm;

use calloop::channel::SyncSender;
use kaze_core::plugin::{PluginCard, PluginInfo, PluginStatus, PluginUi};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver};
use vm::{Failure, Vm};

pub use store::{PluginStore, Source};

#[derive(Debug)]
pub enum Effect {
    Timer { name: String, millis: Option<u64> },
    Ipc(String),
    Exec(String, Vec<String>),
    Http(String),
    State(String, String),
}

pub enum Command {
    Refresh {
        enabled: bool,
        offline: bool,
        reload: Option<String>,
    },
    Offline(bool),
    Action {
        id: String,
        action: String,
        args: Vec<String>,
    },
    Search {
        id: String,
        query: String,
    },
}

pub enum Event {
    Snapshot {
        plugins: Vec<PluginInfo>,
        views: BTreeMap<String, PluginUi>,
        effects: Vec<(String, Effect)>,
        cleanup: Vec<String>,
        parked: bool,
    },
    Updated {
        info: PluginInfo,
        view: Option<Box<PluginUi>>,
        effects: Vec<Effect>,
    },
    Matches {
        id: String,
        query: String,
        items: Vec<PluginCard>,
    },
    Error(String),
}

pub fn start(
    store: PluginStore,
    sender: SyncSender<Event>,
) -> Result<mpsc::SyncSender<Command>, String> {
    let (tx, rx) = mpsc::sync_channel(32);
    std::thread::Builder::new()
        .name("kaze-plugin-vm".into())
        .spawn(move || worker(store, sender, rx))
        .map_err(|err| err.to_string())?;
    Ok(tx)
}

pub fn snapshot_parked(
    store: &PluginStore,
    enabled: bool,
    offline: bool,
) -> Result<Option<Event>, String> {
    if enabled && !store.grants()?.is_empty() {
        return Ok(None);
    }
    refresh(store, &mut BTreeMap::new(), enabled, offline, None).map(Some)
}

struct Loaded {
    info: PluginInfo,
    fingerprint: [u8; 32],
    vm: Option<Vm>,
    view: Option<PluginUi>,
    action_errors: u8,
    search_errors: u8,
}

impl Loaded {
    fn fail(&mut self, failure: Failure, search: bool) -> bool {
        let errors = if search {
            &mut self.search_errors
        } else {
            &mut self.action_errors
        };
        *errors = errors.saturating_add(1);
        if failure.fatal || *errors >= 3 {
            self.info.status = PluginStatus::Faulted {
                reason: failure.reason,
            };
            self.vm = None;
            self.view = None;
            kaze_core::trim_glibc_heap();
            true
        } else {
            false
        }
    }
}

fn worker(store: PluginStore, sender: SyncSender<Event>, commands: Receiver<Command>) {
    let mut plugins: BTreeMap<String, Loaded> = BTreeMap::new();
    let mut offline = false;
    for command in commands {
        match command {
            Command::Refresh {
                enabled,
                offline: value,
                reload,
            } => {
                offline = value;
                let event = refresh(&store, &mut plugins, enabled, offline, reload.as_deref())
                    .unwrap_or_else(Event::Error);
                if matches!(event, Event::Snapshot { parked: true, .. }) {
                    drop(plugins);
                    kaze_core::trim_glibc_heap();
                    let _ = sender.send(event);
                    return;
                }
                if sender.send(event).is_err() {
                    return;
                }
            }
            Command::Offline(value) => offline = value,
            Command::Action { id, action, args } => {
                let Some(record) = plugins.get_mut(&id) else {
                    continue;
                };
                let Some(vm) = &record.vm else {
                    continue;
                };
                match vm.action(&action, &args, offline) {
                    Ok((view, effects)) => {
                        record.action_errors = 0;
                        if record.view.as_ref() != Some(&view) || !effects.is_empty() {
                            record.view = Some(view.clone());
                            if sender
                                .send(Event::Updated {
                                    info: record.info.clone(),
                                    view: Some(Box::new(view)),
                                    effects,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                    Err(failure) => {
                        if record.fail(failure, false)
                            && sender
                                .send(Event::Updated {
                                    info: record.info.clone(),
                                    view: None,
                                    effects: Vec::new(),
                                })
                                .is_err()
                        {
                            return;
                        }
                    }
                }
            }
            Command::Search { id, query } => {
                let Some(record) = plugins.get_mut(&id) else {
                    continue;
                };
                let Some(vm) = &record.vm else {
                    continue;
                };
                let items = match vm.search(&query, offline) {
                    Ok((items, effects)) => {
                        record.search_errors = 0;
                        if !effects.is_empty()
                            && sender
                                .send(Event::Updated {
                                    info: record.info.clone(),
                                    view: record.view.clone().map(Box::new),
                                    effects,
                                })
                                .is_err()
                        {
                            return;
                        }
                        items
                    }
                    Err(failure) => {
                        if record.fail(failure, true)
                            && sender
                                .send(Event::Updated {
                                    info: record.info.clone(),
                                    view: None,
                                    effects: Vec::new(),
                                })
                                .is_err()
                        {
                            return;
                        }
                        Vec::new()
                    }
                };
                if sender.send(Event::Matches { id, query, items }).is_err() {
                    return;
                }
            }
        }
    }
}

fn refresh(
    store: &PluginStore,
    plugins: &mut BTreeMap<String, Loaded>,
    enabled: bool,
    offline: bool,
    reload: Option<&str>,
) -> Result<Event, String> {
    let sources = store.list()?;
    let grants = if enabled {
        store.grants()?
    } else {
        BTreeMap::new()
    };
    let mut next = BTreeMap::new();
    let mut cleanup = Vec::new();
    let mut effects = Vec::new();
    let mut has_enabled = false;
    let mut failed_load = false;
    for (id, source) in sources {
        let allowed = grants.get(&id);
        has_enabled |= allowed.is_some();
        let previous = plugins.remove(&id);
        let (source, info, fingerprint) = match source {
            Ok(source) => {
                let permissions = source.manifest.permissions.clone();
                let granted: BTreeSet<_> = allowed
                    .into_iter()
                    .flatten()
                    .filter(|v| permissions.contains(v))
                    .copied()
                    .collect();
                let fingerprint = source.fingerprint;
                let info = PluginInfo {
                    id: id.clone(),
                    version: source.manifest.version.clone(),
                    source_revision: Some(source.revision()),
                    extension_points: source.manifest.extension_points.clone(),
                    permissions,
                    granted,
                    status: if allowed.is_some() {
                        PluginStatus::Loading
                    } else {
                        PluginStatus::Disabled
                    },
                };
                (Some(source), info, fingerprint)
            }
            Err(reason) => (
                None,
                PluginInfo {
                    id: id.clone(),
                    version: String::new(),
                    source_revision: None,
                    extension_points: BTreeSet::new(),
                    permissions: BTreeSet::new(),
                    granted: BTreeSet::new(),
                    status: PluginStatus::Faulted { reason },
                },
                [0; 32],
            ),
        };
        if let Some(previous) = previous {
            if reload != Some(id.as_str())
                && reload != Some("all")
                && previous.fingerprint == fingerprint
                && previous.info.granted == info.granted
                && allowed.is_some()
                && !matches!(previous.info.status, PluginStatus::Disabled)
            {
                next.insert(id, previous);
                continue;
            }
            if previous.vm.is_some() {
                cleanup.push(id.clone());
            }
        }
        let mut record = Loaded {
            info,
            fingerprint,
            vm: None,
            view: None,
            action_errors: 0,
            search_errors: 0,
        };
        if let Some(source) = source.filter(|_| allowed.is_some()) {
            match Vm::load(source, record.info.granted.clone(), offline, store.clone()) {
                Ok((vm, mut view, new_effects)) => {
                    if view.prefix.as_ref().is_some_and(|prefix| {
                        next.values().any(|r: &Loaded| {
                            r.view.as_ref().and_then(|v| v.prefix.as_ref()) == Some(prefix)
                        })
                    }) {
                        view.prefix = None;
                    }
                    record.info.status = PluginStatus::Running;
                    record.view = Some(view);
                    record.vm = Some(vm);
                    effects.extend(new_effects.into_iter().map(|effect| (id.clone(), effect)));
                }
                Err(failure) => {
                    failed_load = true;
                    record.info.status = PluginStatus::Faulted {
                        reason: failure.reason,
                    }
                }
            }
        }
        next.insert(id, record);
    }
    cleanup.extend(plugins.keys().cloned());
    *plugins = next;
    if failed_load || !cleanup.is_empty() {
        kaze_core::trim_glibc_heap();
    }
    Ok(Event::Snapshot {
        plugins: plugins.values().map(|r| r.info.clone()).collect(),
        views: plugins
            .iter()
            .filter_map(|(id, r)| Some((id.clone(), r.view.clone()?)))
            .collect(),
        effects,
        cleanup,
        parked: !has_enabled,
    })
}

#[cfg(test)]
mod tests;
