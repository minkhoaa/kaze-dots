use std::{collections::BTreeMap, io};

use serde_json::Value;

use super::{mango_output_backend::connector, mango_runtime::dispatch};
use crate::compositor_event_subscriptions::Changes;
use crate::compositor_runtime::LineProtocol;
use crate::wire::{coord, flag, single_line, text};
use crate::workspace_backend::{Workspace, WorkspaceWindow};

pub const GET_CLIENTS: &str = "get all-clients";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    pub active: bool,
    pub active_client: String,
    pub active_app: String,
    pub active_title: String,
    pub tags: Vec<Workspace>,
}

#[derive(Debug)]
pub struct Client {
    pub window: WorkspaceWindow,
    pub tags: Vec<u32>,
    pub focused: bool,
}

#[derive(Debug, Default)]
pub struct State {
    pub monitors: BTreeMap<String, Monitor>,
    pub clients: Vec<Client>,
}

fn id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|n| n.to_string()))
}

fn tags(value: &Value) -> impl Iterator<Item = u32> + '_ {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| u32::try_from(v.as_u64()?).ok())
        .filter(|n| *n > 0)
}

impl LineProtocol for State {
    const SUBSCRIBE: &'static [u8] = b"watch all-monitors\n";

    fn receive(&mut self, line: &str) -> io::Result<Changes> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Ok(Changes::empty());
        };
        let Some(items) = value["monitors"].as_array() else {
            return Ok(Changes::empty());
        };
        self.monitors = items
            .iter()
            .filter_map(|v| {
                let name = v["name"].as_str().filter(|s| !s.is_empty())?;
                let active = &v["active_client"];
                let mut workspaces: Vec<_> = v["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| {
                        let index = u32::try_from(t["index"].as_u64()?).ok()?.checked_sub(1)?;
                        let number = (index + 1).to_string();
                        Some(Workspace {
                            id: number.clone(),
                            name: number,
                            output: name.into(),
                            index: index + 1,
                            coordinates: vec![index],
                            active: flag(t, "is_active"),
                            urgent: flag(t, "is_urgent"),
                            occupied: t["client_count"].as_u64().is_some_and(|n| n > 0),
                        })
                    })
                    .collect();
                for index in tags(&v["active_tags"]) {
                    if let Some(ws) = workspaces.iter_mut().find(|ws| ws.index == index) {
                        ws.active = true;
                    }
                }
                Some((
                    name.into(),
                    Monitor {
                        active: flag(v, "active"),
                        active_client: id(&active["id"]).unwrap_or_default(),
                        active_app: text(active, "appid"),
                        active_title: single_line(active["title"].as_str().unwrap_or_default()),
                        tags: workspaces,
                    },
                ))
            })
            .collect();
        Ok(Changes::WORKSPACES | Changes::OUTPUTS | Changes::WINDOWS)
    }
}

impl State {
    pub fn load_clients(&mut self, value: &Value) -> Option<()> {
        self.clients = value["clients"]
            .as_array()?
            .iter()
            .filter_map(|v| {
                Some(Client {
                    window: WorkspaceWindow {
                        window_id: id(&v["id"])?,
                        app_id: text(v, "appid"),
                        title: single_line(v["title"].as_str().unwrap_or_default()),
                        output: text(v, "monitor"),
                        x: coord(&v["x"]),
                        y: coord(&v["y"]),
                        ..Default::default()
                    },
                    tags: tags(&v["tags"]).collect(),
                    focused: flag(v, "is_focused"),
                })
            })
            .collect();
        Some(())
    }

    pub fn focused_output(&self) -> Option<&str> {
        self.monitors
            .iter()
            .find(|(_, monitor)| monitor.active)
            .or_else(|| self.monitors.first_key_value())
            .map(|(name, _)| name.as_str())
    }

    pub fn workspaces(&self, output: Option<&str>) -> Vec<Workspace> {
        let Some(name) = output.or_else(|| self.focused_output()) else {
            return vec![];
        };
        let Some(monitor) = self.monitors.get(name) else {
            return vec![];
        };
        let mut workspaces = monitor.tags.clone();
        if !workspaces.is_empty() && workspaces.iter().all(|w| w.active) {
            let focused = self
                .clients
                .iter()
                .find(|c| c.window.output == name && c.window.window_id == monitor.active_client)
                .or_else(|| {
                    self.clients
                        .iter()
                        .find(|c| c.window.output == name && c.focused)
                });
            if let Some(client) = focused {
                for ws in &mut workspaces {
                    ws.active = client.tags.contains(&ws.index);
                }
                if !workspaces.iter().any(|ws| ws.active) {
                    workspaces[0].active = true;
                }
            }
        }
        workspaces
    }

    pub fn windows(&self, output: Option<&str>) -> Vec<WorkspaceWindow> {
        self.clients
            .iter()
            .filter(|c| output.is_none_or(|name| c.window.output == name))
            .flat_map(|c| {
                c.tags.iter().map(|tag| WorkspaceWindow {
                    workspace_key: tag.to_string(),
                    ..c.window.clone()
                })
            })
            .collect()
    }
}

pub fn activate(tag: &str, output: Option<&str>) -> Option<String> {
    let tag = tag.parse::<u32>().ok().filter(|n| *n > 0)?;
    Some(match output {
        Some(output) => dispatch(&format!("viewcrossmon,{tag},{}", connector(output)?)),
        None => dispatch(&format!("view,{tag}")),
    })
}

pub fn focus_window(id: &str) -> Option<String> {
    Some(dispatch(&format!("focusid client,{}", connector(id)?)))
}
