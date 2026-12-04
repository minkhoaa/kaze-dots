use std::collections::BTreeMap;

pub fn wlr_identity(handle: u64) -> String {
    if handle == 0 {
        String::new()
    } else {
        format!("wlr:{handle}")
    }
}

pub fn is_wlr_identity(identity: &str) -> bool {
    identity.starts_with("wlr:")
}

use wayland_client::{
    backend::ObjectId,
    protocol::{wl_output::WlOutput, wl_seat::WlSeat},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{Event, State, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1 as Manager},
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ToplevelProperties {
    pub title: String,
    pub app_id: String,
    pub identifier: String,
    pub outputs: Vec<WlOutput>,
    pub output_announced: bool,
    pub activated: bool,
    pub minimized: Option<bool>,
    pub fullscreen: bool,
}

impl ToplevelProperties {
    pub fn matches_app(&self, id: &str, class: &str) -> bool {
        matches_app_id(&self.app_id, id, class)
    }

    pub fn matches_output(&self, output: Option<&WlOutput>) -> bool {
        output.is_none_or(|output| !self.output_announced || self.outputs.contains(output))
    }
}

pub(crate) fn matches_app_id(app_id: &str, id: &str, class: &str) -> bool {
    fn normalized(value: &str) -> impl Iterator<Item = u8> + '_ {
        value
            .bytes()
            .filter(|b| !matches!(b, b'.' | b'-' | b'_') && !b.is_ascii_whitespace())
            .map(|b| b.to_ascii_lowercase())
    }
    !app_id.is_empty()
        && [id, class].into_iter().any(|candidate| {
            !candidate.is_empty()
                && (app_id.eq_ignore_ascii_case(candidate)
                    || (normalized(app_id).next().is_some()
                        && normalized(app_id).eq(normalized(candidate))))
        })
}

#[derive(Debug)]
pub struct Toplevel<H> {
    pub handle: H,
    pub order: u64,
    pub generation: u64,
    pub properties: ToplevelProperties,
}

struct Pending<H> {
    handle: H,
    pending: ToplevelProperties,
    committed: Option<Toplevel<H>>,
}

pub(crate) struct ToplevelBatch<H> {
    items: BTreeMap<u64, Pending<H>>,
    next: u64,
    generation: u64,
    revision: u64,
}

impl<H> Default for ToplevelBatch<H> {
    fn default() -> Self {
        Self {
            items: BTreeMap::new(),
            next: 0,
            generation: 0,
            revision: 0,
        }
    }
}

fn single_line_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, '\r' | '\n') {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = ch == ' ';
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

impl<H: Clone + Eq> ToplevelBatch<H> {
    pub fn add(&mut self, handle: H) {
        let order = self.next;
        self.next += 1;
        self.items.insert(
            order,
            Pending {
                handle,
                pending: ToplevelProperties::default(),
                committed: None,
            },
        );
    }

    pub fn edit(&mut self, handle: &H) -> Option<&mut ToplevelProperties> {
        self.items
            .values_mut()
            .find(|item| &item.handle == handle)
            .map(|item| &mut item.pending)
    }

    pub fn done(&mut self, handle: &H) {
        let mut newly_activated = false;
        let mut changed = false;
        if let Some((&order, item)) = self.items.iter_mut().find(|(_, item)| {
            &item.handle == handle
                && item
                    .committed
                    .as_ref()
                    .is_none_or(|committed| committed.properties != item.pending)
        }) {
            newly_activated = item.pending.activated
                && item
                    .committed
                    .as_ref()
                    .is_none_or(|old| !old.properties.activated);
            if newly_activated {
                self.generation += 1;
            }
            let generation = if newly_activated {
                self.generation
            } else {
                item.committed.as_ref().map_or(0, |old| old.generation)
            };
            item.committed = Some(Toplevel {
                handle: handle.clone(),
                order,
                generation,
                properties: item.pending.clone(),
            });
            changed = true;
        }
        if newly_activated {
            for item in self.items.values_mut() {
                if &item.handle != handle {
                    item.pending.activated = false;
                    if let Some(committed) = item.committed.as_mut() {
                        committed.properties.activated = false;
                    }
                }
            }
        }
        if changed {
            self.revision += 1;
        }
    }

    pub fn remove(&mut self, handle: &H) {
        if self
            .items
            .iter()
            .find_map(|(order, item)| (&item.handle == handle).then_some(*order))
            .and_then(|order| self.items.remove(&order))
            .is_some_and(|item| item.committed.is_some())
        {
            self.revision += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Toplevel<H>> {
        self.items
            .values()
            .filter_map(|item| item.committed.as_ref())
    }

    pub fn drain(&mut self) -> impl Iterator<Item = H> {
        self.revision += 1;
        std::mem::take(&mut self.items)
            .into_values()
            .map(|item| item.handle)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

#[derive(Default)]
pub struct WaylandToplevels {
    pub(crate) manager: Option<Manager>,
    batch: ToplevelBatch<Handle>,
}

impl WaylandToplevels {
    pub fn is_bound(&self) -> bool {
        self.manager.as_ref().is_some_and(Proxy::is_alive)
    }
    pub fn revision(&self) -> u64 {
        self.batch.revision()
    }
    pub fn windows(&self) -> impl Iterator<Item = &Toplevel<Handle>> {
        self.batch.iter()
    }
    pub fn current(&self) -> Option<&Toplevel<Handle>> {
        self.windows()
            .filter(|window| window.properties.activated)
            .max_by_key(|window| window.generation)
    }
    pub fn current_output(&self) -> Option<&WlOutput> {
        self.current()?.properties.outputs.last()
    }
    pub fn any_fullscreen(&self) -> bool {
        self.windows().any(|window| window.properties.fullscreen)
    }
    pub fn minimized(&self, handle: &Handle) -> Option<bool> {
        self.windows()
            .find(|item| &item.handle == handle)?
            .properties
            .minimized
    }

    pub fn contains(&self, id: &ObjectId) -> bool {
        self.windows().any(|window| window.handle.id() == *id)
    }

    pub fn match_by_title_and_app_id(
        &self,
        title: &str,
        app_id: &str,
        preferred: Option<&WlOutput>,
    ) -> Option<&Toplevel<Handle>> {
        self.windows()
            .filter(|item| item.properties.title == title && item.properties.app_id == app_id)
            .max_by_key(|item| {
                (
                    preferred.is_some_and(|output| item.properties.outputs.last() == Some(output)),
                    item.properties.activated,
                    item.generation,
                    item.order,
                )
            })
    }

    pub fn activate(&self, handle: &Handle, seat: &WlSeat) -> bool {
        if self.contains(&handle.id()) && handle.is_alive() && seat.is_alive() {
            handle.activate(seat);
            true
        } else {
            false
        }
    }

    pub fn minimize(&self, handle: &Handle) -> bool {
        if self.contains(&handle.id()) && handle.is_alive() {
            handle.set_minimized();
            true
        } else {
            false
        }
    }

    pub fn close(&self, handle: &Handle) -> bool {
        if self.contains(&handle.id()) && handle.is_alive() {
            handle.close();
            true
        } else {
            false
        }
    }

    pub fn cleanup(&mut self) {
        if let Some(manager) = self.manager.take().filter(Proxy::is_alive) {
            manager.stop();
        }
        for handle in self.batch.drain().filter(Proxy::is_alive) {
            handle.destroy();
        }
    }
}

impl Drop for WaylandToplevels {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl<S: AsMut<WaylandToplevels> + Dispatch<Manager, ()> + Dispatch<Handle, ()> + 'static>
    Dispatch<Manager, (), S> for WaylandToplevels
{
    fn event(
        state: &mut S,
        manager: &Manager,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        let state = state.as_mut();
        let current = state.manager.as_ref() == Some(manager);
        match event {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } if current => {
                state.batch.add(toplevel)
            }
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => toplevel.destroy(),
            zwlr_foreign_toplevel_manager_v1::Event::Finished if current => {
                state.manager = None;
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(S, Manager, [zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (Handle, ())]);
}

impl<S: AsMut<WaylandToplevels> + Dispatch<Handle, ()>> Dispatch<Handle, (), S>
    for WaylandToplevels
{
    fn event(
        state: &mut S,
        handle: &Handle,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        let batch = &mut state.as_mut().batch;
        match event {
            Event::Done => batch.done(handle),
            Event::Closed => {
                batch.remove(handle);
                if handle.is_alive() {
                    handle.destroy();
                }
            }
            event => {
                if let Some(pending) = batch.edit(handle) {
                    match event {
                        Event::Title { title } => pending.title = single_line_title(&title),
                        Event::AppId { app_id } => pending.app_id = app_id,
                        Event::OutputEnter { output } => {
                            pending.output_announced = true;
                            if !pending.outputs.contains(&output) {
                                pending.outputs.push(output);
                            }
                        }
                        Event::OutputLeave { output } => {
                            pending.outputs.retain(|item| item != &output)
                        }
                        Event::State { state } => {
                            let states = state
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .copied()
                                .map(u32::from_ne_bytes);
                            let (mut activated, mut minimized, mut fullscreen) =
                                (false, false, false);
                            for value in states {
                                activated |= value == State::Activated as u32;
                                minimized |= value == State::Minimized as u32;
                                fullscreen |= value == State::Fullscreen as u32;
                            }
                            pending.activated = activated;
                            pending.minimized = Some(minimized);
                            pending.fullscreen = fullscreen;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_published_only_on_done_and_closed() {
        let mut list = ToplevelBatch::default();
        list.add(4);
        list.edit(&4).expect("pending window").title = "first".into();
        assert_eq!(list.iter().count(), 0);
        list.done(&4);
        let revision = list.revision();
        list.done(&4);
        assert_eq!(list.revision(), revision);
        list.edit(&4).expect("pending window").title = "second".into();
        assert_eq!(
            list.iter()
                .next()
                .expect("committed window")
                .properties
                .title,
            "first"
        );
        list.remove(&4);
        assert_eq!(list.iter().count(), 0);
        assert_eq!(list.revision(), revision + 1);
    }

    #[test]
    fn activation_is_exclusive_and_titles_collapse_newlines() {
        let mut list = ToplevelBatch::default();
        list.add(1);
        list.add(2);
        let p1 = list.edit(&1).expect("window 1");
        p1.title = single_line_title("line1\nline2\r\nline3");
        p1.activated = true;
        list.done(&1);
        let p2 = list.edit(&2).expect("window 2");
        p2.activated = true;
        list.done(&2);
        let w1 = list.iter().find(|w| w.handle == 1).expect("committed 1");
        let w2 = list.iter().find(|w| w.handle == 2).expect("committed 2");
        assert_eq!(w1.properties.title, "line1 line2 line3");
        assert!(!w1.properties.activated);
        assert!(w2.properties.activated);
    }
}
