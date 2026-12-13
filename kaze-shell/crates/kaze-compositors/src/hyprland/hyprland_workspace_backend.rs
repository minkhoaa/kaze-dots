use std::collections::{BTreeMap, BTreeSet};
use std::io;

use serde_json::Value;

use super::hyprland_event_handler::Event;
use super::hyprland_runtime::{lua_string, safe_argument};
use super::hyprland_window_id::{format_window_address, parse_window_address};
use crate::compositor_event_subscriptions::Changes;
use crate::unix_socket::invalid;
use crate::wire::{coord, flag, single_line, text};
use crate::workspace_backend::{Workspace, WorkspaceSnapshot, WorkspaceWindow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schema {
    Legacy,
    Typed,
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Named,
    Numbered,
    Special,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    key: String,
    selector: String,
    kind: Kind,
    number: u32,
    legacy: Option<i32>,
}

fn number(value: &str) -> Option<u32> {
    if !value.bytes().all(|v| v.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|n| *n != 0)
}

fn special(value: &str) -> bool {
    value == "special" || value.starts_with("special:")
}

impl Identity {
    fn legacy(id: i32, name: &str) -> Self {
        let key = id.to_string();
        let (kind, selector) = if id >= 0 {
            (Kind::Numbered, key.clone())
        } else if special(name) {
            (Kind::Special, name.to_owned())
        } else if name.is_empty() {
            (Kind::Named, String::new())
        } else {
            (Kind::Named, format!("name:{name}"))
        };
        Self {
            key,
            selector,
            kind,
            number: u32::try_from(id).unwrap_or_default(),
            legacy: Some(id),
        }
    }

    fn typed(selector: &str, kind: Kind, number: u32) -> Self {
        Self {
            key: selector.into(),
            selector: selector.into(),
            kind,
            number,
            legacy: None,
        }
    }

    fn parse(value: &Value, schema: Schema) -> Option<Self> {
        let obj = value.as_object()?;
        if schema == Schema::Legacy {
            if obj.contains_key("address") || obj.contains_key("type") {
                return None;
            }
            let id = i32::try_from(value["id"].as_i64()?).ok()?;
            return Some(Self::legacy(id, value["name"].as_str().unwrap_or_default()));
        }
        let address = value["address"].as_str().filter(|s| !s.is_empty())?;
        let id = obj.get("id");
        match (schema, value["type"].as_str()?, id) {
            (_, "special", None) => Some(Self::typed(address, Kind::Special, 0)),
            (Schema::Typed, "named", None) | (Schema::Normal, "normal", None) => {
                Some(Self::typed(&format!("name:{address}"), Kind::Named, 0))
            }
            (Schema::Typed, "numbered", None) => {
                Some(Self::typed(address, Kind::Numbered, number(address)?))
            }
            (Schema::Normal, "normal", Some(id)) => {
                let n = u32::try_from(id.as_u64()?).ok()?;
                (n > 0 && address == n.to_string()).then(|| Self::typed(address, Kind::Numbered, n))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    identity: Identity,
    name: String,
    monitor: String,
    ordinal: u32,
}

impl Entry {
    fn ordinal_key(&self) -> String {
        if self.identity.legacy.is_some_and(|id| id < 0) {
            format!("name:{}", self.name)
        } else {
            self.identity.key.clone()
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Workspaces {
    schema: Option<Schema>,
    entries: Vec<Entry>,
    next_ordinal: u32,
    pub active: BTreeMap<String, String>,
    pub snapshot: WorkspaceSnapshot,
}

impl Workspaces {
    pub fn schema(&self) -> Option<Schema> {
        self.schema
    }

    pub fn load_workspaces(&mut self, value: &Value, rules: &Value) -> io::Result<()> {
        let items = value
            .as_array()
            .ok_or_else(|| invalid("expected Hyprland workspaces array"))?;
        if items.is_empty() && self.schema.is_none() {
            return Err(invalid("unknown Hyprland workspace schema"));
        }
        let candidates: Vec<_> = [Schema::Legacy, Schema::Typed, Schema::Normal]
            .into_iter()
            .filter(|candidate| {
                items
                    .iter()
                    .all(|item| Identity::parse(item, *candidate).is_some())
            })
            .collect();
        let schema = match self.schema {
            Some(schema) if candidates.contains(&schema) => schema,
            None if candidates.len() == 1 => candidates[0],
            _ => {
                return Err(invalid(
                    "mixed, ambiguous or changed Hyprland workspace schema",
                ))
            }
        };
        let mut entries: Vec<_> = items
            .iter()
            .map(|item| {
                let identity = Identity::parse(item, schema)
                    .ok_or_else(|| invalid("invalid Hyprland workspace"))?;
                Ok(Entry {
                    identity,
                    name: text(item, "name"),
                    monitor: text(item, "monitor"),
                    ordinal: 0,
                })
            })
            .collect::<io::Result<_>>()?;
        let mut seen: BTreeSet<_> = entries.iter().map(Entry::ordinal_key).collect();
        for item in rules.as_array().into_iter().flatten() {
            if !item.is_object() || item["enabled"].as_bool() == Some(false) {
                continue;
            }
            let Some(selector) = item["workspaceString"].as_str() else {
                continue;
            };
            let default = text(item, "defaultName");
            let (identity, name) = if let Some(name) =
                selector.strip_prefix("name:").filter(|s| !s.is_empty())
            {
                if schema == Schema::Legacy {
                    (Identity::legacy(-1, name), name.to_owned())
                } else {
                    (
                        Identity::typed(selector, Kind::Named, 0),
                        if default.is_empty() {
                            name.to_owned()
                        } else {
                            default
                        },
                    )
                }
            } else if let Some(n) = number(selector) {
                let key = n.to_string();
                let identity = if schema == Schema::Legacy {
                    let Ok(n) = i32::try_from(n) else {
                        continue;
                    };
                    Identity::legacy(n, "")
                } else {
                    Identity::typed(&key, Kind::Numbered, n)
                };
                if !default.is_empty() {
                    if let Some(entry) = entries.iter_mut().find(|entry| {
                        entry.identity.key == key && (entry.name.is_empty() || entry.name == key)
                    }) {
                        entry.name.clone_from(&default);
                    }
                }
                (identity, default)
            } else {
                continue;
            };
            let entry = Entry {
                identity,
                name,
                monitor: text(item, "monitor"),
                ordinal: 0,
            };
            if flag(item, "persistent") && seen.insert(entry.ordinal_key()) {
                entries.push(entry);
            }
        }
        let old: BTreeMap<_, _> = self
            .entries
            .iter()
            .map(|entry| (entry.ordinal_key(), entry.ordinal))
            .collect();
        for entry in &mut entries {
            entry.ordinal = old.get(&entry.ordinal_key()).copied().unwrap_or_else(|| {
                let ordinal = self.next_ordinal;
                self.next_ordinal = self.next_ordinal.saturating_add(1);
                ordinal
            });
        }
        self.schema = Some(schema);
        self.entries = entries;
        self.recompute();
        Ok(())
    }

    pub fn load_monitors(&mut self, value: &Value) -> io::Result<()> {
        let schema = self
            .schema
            .ok_or_else(|| invalid("unknown Hyprland workspace schema"))?;
        let mut active = BTreeMap::new();
        let mut overlays = BTreeMap::new();
        for item in value
            .as_array()
            .ok_or_else(|| invalid("expected Hyprland monitors array"))?
        {
            let Some(name) = item["name"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if item["activeWorkspace"].is_object() {
                let id = Identity::parse(&item["activeWorkspace"], schema)
                    .ok_or_else(|| invalid("invalid active workspace identity"))?;
                active.insert(name.to_owned(), id.key);
            }
            if let Some(id) = Identity::parse(&item["specialWorkspace"], schema)
                .filter(|id| id.kind == Kind::Special)
            {
                overlays.insert(name.to_owned(), id.key);
            }
        }
        self.active = active;
        self.snapshot.overlay_by_output = overlays;
        self.recompute();
        Ok(())
    }

    pub fn load_clients(&mut self, value: &Value) -> io::Result<()> {
        let schema = self
            .schema
            .ok_or_else(|| invalid("unknown Hyprland workspace schema"))?;
        let mut windows = BTreeMap::new();
        let mut focused = None;
        for item in value
            .as_array()
            .ok_or_else(|| invalid("expected Hyprland clients array"))?
        {
            let Some(address) = item["address"]
                .as_u64()
                .or_else(|| parse_window_address(item["address"].as_str()?))
            else {
                continue;
            };
            let id = format_window_address(address);
            let workspace_key = if item["workspace"].is_object() {
                Identity::parse(&item["workspace"], schema)
                    .ok_or_else(|| invalid("invalid client workspace identity"))?
                    .key
            } else if schema == Schema::Legacy {
                "-1".into()
            } else {
                String::new()
            };
            let mut app_id = text(item, "class");
            if app_id.is_empty() {
                app_id = text(item, "initialClass");
            }
            let urgent = item["urgent"]
                .as_bool()
                .unwrap_or_else(|| self.snapshot.windows.get(&id).is_some_and(|w| w.urgent));
            if flag(item, "focused") {
                focused = Some(id.clone());
            }
            windows.insert(
                id.clone(),
                WorkspaceWindow {
                    window_id: id,
                    workspace_key,
                    app_id,
                    title: single_line(item["title"].as_str().unwrap_or_default()),
                    x: coord(&item["at"][0]),
                    y: coord(&item["at"][1]),
                    urgent,
                    ..Default::default()
                },
            );
        }
        self.snapshot.focused_window = focused.or_else(|| {
            self.snapshot
                .focused_window
                .take()
                .filter(|id| windows.contains_key(id))
        });
        self.snapshot.windows = windows;
        self.recompute();
        Ok(())
    }

    fn event_identity(&self, selector: &str, name: &str) -> Option<Identity> {
        if self.schema? == Schema::Legacy {
            let id: i32 = selector.parse().ok()?;
            return Some(
                self.entries
                    .iter()
                    .find(|e| e.identity.legacy == Some(id))
                    .map(|e| e.identity.clone())
                    .unwrap_or_else(|| Identity::legacy(id, name)),
            );
        }
        if selector
            .strip_prefix("name:")
            .is_some_and(|s| !s.is_empty())
        {
            Some(Identity::typed(selector, Kind::Named, 0))
        } else if special(selector) {
            Some(Identity::typed(selector, Kind::Special, 0))
        } else {
            Some(Identity::typed(selector, Kind::Numbered, number(selector)?))
        }
    }

    pub fn activate(&self, id: &str, lua: bool) -> Option<String> {
        let selector = self
            .entries
            .iter()
            .find(|entry| entry.identity.key == id)
            .map(|entry| entry.identity.selector.as_str())
            .unwrap_or(id);
        if selector.parse::<i32>().is_ok_and(|n| n < 0) {
            return None;
        }
        safe_argument(selector)?;
        Some(if lua {
            format!(
                "dispatch hl.dsp.focus({{workspace = {}}})",
                lua_string(selector)
            )
        } else {
            format!("dispatch workspace {selector}")
        })
    }

    pub fn event(&mut self, event: Event<'_>) -> Changes {
        let refresh = match event.name {
            "configreloaded" => Changes::WORKSPACES | Changes::WINDOWS | Changes::OUTPUTS,
            "activewindowv2" => {
                let [address, _, _] = event.args();
                self.snapshot.focused_window = parse_window_address(address)
                    .filter(|n| *n != 0)
                    .map(format_window_address);
                if self.snapshot.focused_window.is_some() {
                    Changes::WINDOWS
                } else {
                    Changes::empty()
                }
            }
            "focusedmonv2" | "workspacev2" => {
                let [first, second] = event.args();
                let (selector, name) = if event.name == "focusedmonv2" {
                    (second, "")
                } else {
                    (first, second)
                };
                let Some(id) = self.event_identity(selector, name) else {
                    return Changes::WORKSPACES | Changes::WINDOWS | Changes::OUTPUTS;
                };
                if event.name == "focusedmonv2" && !first.is_empty() {
                    self.active.insert(first.into(), id.key.clone());
                }
                for window in self
                    .snapshot
                    .windows
                    .values_mut()
                    .filter(|w| w.workspace_key == id.key)
                {
                    window.urgent = false;
                }
                if event.name == "workspacev2" {
                    Changes::OUTPUTS
                } else {
                    Changes::empty()
                }
            }
            "activespecial" | "activespecialv2" => Changes::OUTPUTS,
            "createworkspacev2" | "destroyworkspacev2" | "moveworkspacev2" | "renameworkspace" => {
                let [first, second, third] = event.args();
                let name = if event.name == "moveworkspacev2" {
                    second
                } else {
                    event
                        .data
                        .split_once(',')
                        .map(|(_, s)| s)
                        .unwrap_or_default()
                };
                let Some(id) = self.event_identity(first, name) else {
                    return Changes::WORKSPACES | Changes::WINDOWS | Changes::OUTPUTS;
                };
                let entry = self.entries.iter_mut().find(|e| e.identity.key == id.key);
                match event.name {
                    "createworkspacev2" if !name.is_empty() => {
                        if let Some(entry) = entry {
                            entry.name = name.into();
                        } else {
                            self.entries.push(Entry {
                                identity: id,
                                name: name.into(),
                                monitor: String::new(),
                                ordinal: self.next_ordinal,
                            });
                            self.next_ordinal = self.next_ordinal.saturating_add(1);
                        }
                        Changes::WORKSPACES
                    }
                    "destroyworkspacev2" => {
                        self.entries.retain(|e| e.identity.key != id.key);
                        self.active.retain(|_, key| key != &id.key);
                        self.snapshot
                            .overlay_by_output
                            .retain(|_, key| key != &id.key);
                        self.snapshot
                            .windows
                            .retain(|_, w| w.workspace_key != id.key);
                        if self
                            .snapshot
                            .focused_window
                            .as_ref()
                            .is_some_and(|focused| !self.snapshot.windows.contains_key(focused))
                        {
                            self.snapshot.focused_window = None;
                        }
                        Changes::OUTPUTS
                    }
                    "moveworkspacev2" => {
                        if let Some(entry) = entry.filter(|_| !third.is_empty()) {
                            entry.monitor = third.into();
                        }
                        Changes::empty()
                    }
                    "renameworkspace"
                        if self.schema == Some(Schema::Legacy) && !name.is_empty() =>
                    {
                        if let Some(entry) = entry {
                            entry.name = name.into();
                            Changes::empty()
                        } else {
                            Changes::WORKSPACES
                        }
                    }
                    _ => Changes::WORKSPACES | Changes::WINDOWS | Changes::OUTPUTS,
                }
            }
            "changeworkspaceid" => {
                let [old, new, name] = event.args();
                if !self.change_id(old, new, name) {
                    Changes::WORKSPACES | Changes::WINDOWS | Changes::OUTPUTS
                } else {
                    Changes::empty()
                }
            }
            "openwindow" => {
                let [address, name, app, title] = event.args();
                if let Some(addr) = parse_window_address(address).filter(|_| !name.is_empty()) {
                    if self.schema == Some(Schema::Legacy) {
                        if let Some(entry) = self.entries.iter().find(|entry| entry.name == name) {
                            let id = format_window_address(addr);
                            self.snapshot.windows.insert(
                                id.clone(),
                                WorkspaceWindow {
                                    window_id: id,
                                    workspace_key: entry.identity.key.clone(),
                                    app_id: app.into(),
                                    title: single_line(title),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                    Changes::WINDOWS | Changes::OUTPUTS
                } else {
                    Changes::empty()
                }
            }
            "closewindow" => {
                if let Some(addr) = parse_window_address(event.data) {
                    let id = format_window_address(addr);
                    self.snapshot.windows.remove(&id);
                    if self.snapshot.focused_window.as_deref() == Some(&id) {
                        self.snapshot.focused_window = None;
                    }
                    Changes::OUTPUTS
                } else {
                    Changes::empty()
                }
            }
            "movewindowv2" => {
                let [address, selector, name] = event.args();
                if let Some((addr, id)) =
                    parse_window_address(address).zip(self.event_identity(selector, name))
                {
                    if let Some(window) =
                        self.snapshot.windows.get_mut(&format_window_address(addr))
                    {
                        window.workspace_key = id.key;
                    }
                    Changes::WINDOWS | Changes::OUTPUTS
                } else {
                    Changes::WINDOWS
                }
            }
            "urgent" => {
                let Some(addr) = parse_window_address(event.data) else {
                    return Changes::empty();
                };
                let id = format_window_address(addr);
                if let Some(window) = self.snapshot.windows.get_mut(&id) {
                    window.urgent = true;
                    Changes::empty()
                } else {
                    self.snapshot.windows.insert(
                        id.clone(),
                        WorkspaceWindow {
                            window_id: id,
                            urgent: true,
                            ..Default::default()
                        },
                    );
                    Changes::WINDOWS
                }
            }
            _ if event.name.starts_with("monitoradded")
                || event.name.starts_with("monitorremoved") =>
            {
                Changes::WORKSPACES | Changes::OUTPUTS
            }
            _ => Changes::empty(),
        };
        self.recompute();
        refresh
    }

    fn change_id(&mut self, old: &str, new: &str, name: &str) -> bool {
        let Some((old_number, new_number)) = number(old).zip(number(new)) else {
            return false;
        };
        if old_number == new_number {
            return true;
        }
        let old = old_number.to_string();
        let new = new_number.to_string();
        if self.entries.iter().any(|e| e.identity.key == new) {
            return false;
        }
        let Some(identity) = self.event_identity(&new, name) else {
            return false;
        };
        let Some(entry) = self.entries.iter_mut().find(|e| e.identity.key == old) else {
            return false;
        };
        entry.identity = identity;
        if !name.is_empty() {
            entry.name = name.into();
        }
        for key in self.active.values_mut().filter(|key| **key == old) {
            key.clone_from(&new);
        }
        for win in self
            .snapshot
            .windows
            .values_mut()
            .filter(|w| w.workspace_key == old)
        {
            win.workspace_key.clone_from(&new);
        }
        true
    }

    fn recompute(&mut self) {
        let monitors: BTreeMap<_, _> = self
            .entries
            .iter()
            .map(|e| (&e.identity.key, &e.monitor))
            .collect();
        let mut occupied = BTreeSet::new();
        let mut urgent = BTreeSet::new();
        for win in self.snapshot.windows.values_mut() {
            win.output = monitors
                .get(&win.workspace_key)
                .map(|s| (*s).clone())
                .unwrap_or_default();
            occupied.insert(&win.workspace_key);
            if win.urgent {
                urgent.insert(&win.workspace_key);
            }
        }
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.identity.kind != Kind::Special)
            .collect();
        entries.sort_by(|a, b| {
            if let (Some(a), Some(b)) = (a.identity.legacy, b.identity.legacy) {
                return a.cmp(&b);
            }
            let rank = |e: &Entry| {
                if e.identity.kind == Kind::Named {
                    u32::MAX - e.ordinal
                } else {
                    e.identity.number
                }
            };
            (a.identity.kind, rank(a), &a.identity.key).cmp(&(
                b.identity.kind,
                rank(b),
                &b.identity.key,
            ))
        });
        self.snapshot.workspaces = entries
            .into_iter()
            .map(|e| {
                let key = &e.identity.key;
                let coordinate = e.identity.number.checked_sub(1).unwrap_or(e.ordinal);
                Workspace {
                    id: key.clone(),
                    name: e.name.clone(),
                    output: e.monitor.clone(),
                    index: 0,
                    coordinates: vec![coordinate],
                    occupied: occupied.contains(key),
                    urgent: urgent.contains(key),
                    active: !e.monitor.is_empty() && self.active.get(&e.monitor) == Some(key),
                }
            })
            .collect();
    }
}

pub fn workspace_selector(value: &Value) -> Option<String> {
    let schema = match value["type"].as_str() {
        Some("normal") => Schema::Normal,
        Some(_) => Schema::Typed,
        None => Schema::Legacy,
    };
    Identity::parse(value, schema)
        .map(|id| id.selector)
        .filter(|s| !s.is_empty())
}
