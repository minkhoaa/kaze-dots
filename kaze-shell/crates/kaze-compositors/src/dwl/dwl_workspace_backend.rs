use std::collections::BTreeMap;

use crate::wire::single_line;
use crate::workspace_backend::Workspace;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tag {
    active: bool,
    urgent: bool,
    occupied: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Frame {
    active: bool,
    title: String,
    app: String,
    tags: BTreeMap<u32, Tag>,
}

#[derive(Debug, Default)]
struct Output {
    name: String,
    handle: u64,
    pending: Frame,
    published: Frame,
}

#[derive(Debug, Clone)]
pub enum Event {
    Active(bool),
    Title(String),
    AppId(String),
    Tag {
        index: u32,
        flags: u32,
        clients: u32,
    },
    Frame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetTags {
    pub handle: u64,
    pub mask: u32,
    pub toggle_tagset: u32,
}

#[derive(Debug, Default)]
pub struct Backend {
    count: u32,
    outputs: BTreeMap<u64, Output>,
    pub layouts: Vec<String>,
}

impl Backend {
    pub fn tag_count(&mut self, count: u32) {
        self.count = self.count.max(count.min(32));
    }

    pub fn add_output(&mut self, object: u64, name: String, handle: u64) {
        self.outputs.insert(
            object,
            Output {
                name,
                handle,
                ..Default::default()
            },
        );
    }

    pub fn remove_output(&mut self, object: u64) -> Option<u64> {
        self.outputs.remove(&object).map(|o| o.handle)
    }

    pub fn event(&mut self, handle: u64, event: Event) -> bool {
        let Some((object, output)) = self.outputs.iter_mut().find(|(_, o)| o.handle == handle)
        else {
            return false;
        };
        match event {
            Event::Active(value) => output.pending.active = value,
            Event::Title(value) => output.pending.title = single_line(&value),
            Event::AppId(value) => output.pending.app = value,
            Event::Tag {
                index,
                flags,
                clients,
            } if index < 32 => {
                self.count = self.count.max(index + 1);
                output.pending.tags.insert(
                    index,
                    Tag {
                        active: flags & 1 != 0,
                        urgent: flags & 2 != 0,
                        occupied: clients != 0,
                    },
                );
            }
            Event::Frame => {
                let object = *object;
                let active = output.pending.active;
                let mut changed = output.published != output.pending;
                output.published.clone_from(&output.pending);
                if active {
                    for (other, output) in &mut self.outputs {
                        if *other != object {
                            changed |= output.published.active;
                            output.published.active = false;
                            output.pending.active = false;
                        }
                    }
                }
                return changed;
            }
            _ => (),
        }
        false
    }

    pub fn selected_output(&self) -> Option<u64> {
        self.outputs
            .iter()
            .find(|(_, o)| o.published.active)
            .map(|(id, _)| *id)
    }

    fn output(&self, object: Option<u64>) -> Option<&Output> {
        self.outputs.get(
            &object
                .or_else(|| self.selected_output())
                .or_else(|| self.outputs.keys().next().copied())?,
        )
    }

    pub fn workspaces(&self, object: Option<u64>) -> Vec<Workspace> {
        let Some(output) = self.output(object) else {
            return vec![];
        };
        (0..self.count)
            .map(|index| {
                let tag = output
                    .published
                    .tags
                    .get(&index)
                    .copied()
                    .unwrap_or_default();
                Workspace {
                    id: (index + 1).to_string(),
                    name: (index + 1).to_string(),
                    output: output.name.clone(),
                    index: index + 1,
                    coordinates: vec![index],
                    active: tag.active,
                    urgent: tag.urgent,
                    occupied: tag.occupied,
                }
            })
            .collect()
    }

    pub fn focused_client(&self, object: u64) -> Option<(&str, &str)> {
        let frame = &self.output(Some(object))?.published;
        Some((&frame.title, &frame.app))
    }

    pub fn activate(&self, object: Option<u64>, workspace: &Workspace) -> Option<SetTags> {
        let handle = self.output(object)?.handle;
        let index = workspace.coordinates.first().copied().or_else(|| {
            let id = if workspace.id.is_empty() {
                &workspace.name
            } else {
                &workspace.id
            };
            id.parse::<u32>().ok()?.checked_sub(1)
        })?;
        if index >= self.count {
            return None;
        }
        Some(SetTags {
            handle,
            mask: 1u32.checked_shl(index)?,
            toggle_tagset: 0,
        })
    }
}
