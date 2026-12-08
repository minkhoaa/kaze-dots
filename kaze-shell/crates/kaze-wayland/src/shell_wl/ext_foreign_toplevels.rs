use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{Event, ExtForeignToplevelHandleV1 as Handle},
    ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1 as List},
};

use super::wayland_toplevels::{Toplevel, ToplevelBatch};

#[derive(Default)]
pub struct WaylandExtForeignToplevels {
    pub(crate) list: Option<List>,
    batch: ToplevelBatch<Handle>,
}

impl WaylandExtForeignToplevels {
    pub fn is_bound(&self) -> bool {
        self.list.as_ref().is_some_and(Proxy::is_alive)
    }
    pub fn revision(&self) -> u64 {
        self.batch.revision()
    }
    pub fn windows(&self) -> impl Iterator<Item = &Toplevel<Handle>> {
        self.batch.iter()
    }
    pub fn handle_for_identifier(&self, identifier: &str) -> Option<&Handle> {
        if identifier.is_empty() {
            return None;
        }
        self.windows()
            .find(|window| window.properties.identifier == identifier)
            .map(|window| &window.handle)
    }

    pub fn cleanup(&mut self) {
        for handle in self.batch.drain().filter(Proxy::is_alive) {
            handle.destroy();
        }
        if let Some(list) = self.list.take().filter(Proxy::is_alive) {
            list.destroy();
        }
    }
}

pub fn unique_title_match<'a, T>(
    windows: impl IntoIterator<Item = (&'a str, Option<&'a T>)>,
    title: &str,
) -> (Option<&'a T>, usize) {
    let mut count = 0;
    let mut matched = None;
    for (candidate, handle) in windows {
        if handle.is_some() && (title.is_empty() || candidate == title) {
            count += 1;
            matched = handle;
        }
    }
    (if count == 1 { matched } else { None }, count)
}

pub fn unique_handle_for_title<'a>(
    windows: impl IntoIterator<Item = &'a Toplevel<Handle>>,
    title: &str,
) -> (Option<&'a Handle>, usize) {
    let mut matches = windows
        .into_iter()
        .filter(|item| title.is_empty() || item.properties.title == title);
    let first = matches.next().map(|item| &item.handle);
    let rest = matches.count();
    (
        if rest == 0 { first } else { None },
        rest + usize::from(first.is_some()),
    )
}

impl Drop for WaylandExtForeignToplevels {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl<
        S: AsMut<WaylandExtForeignToplevels> + Dispatch<List, ()> + Dispatch<Handle, ()> + 'static,
    > Dispatch<List, (), S> for WaylandExtForeignToplevels
{
    fn event(
        state: &mut S,
        list: &List,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        let state = state.as_mut();
        let current = state.list.as_ref() == Some(list);
        match event {
            ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } if current => {
                state.batch.add(toplevel)
            }
            ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } => toplevel.destroy(),
            ext_foreign_toplevel_list_v1::Event::Finished if current => {
                state.cleanup();
            }
            _ => {}
        }
    }
    wayland_client::event_created_child!(S, List, [ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (Handle, ())]);
}

impl<S: AsMut<WaylandExtForeignToplevels> + Dispatch<Handle, ()>> Dispatch<Handle, (), S>
    for WaylandExtForeignToplevels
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
                        Event::Title { title } => pending.title = title,
                        Event::AppId { app_id } => pending.app_id = app_id,
                        Event::Identifier { identifier } => pending.identifier = identifier,
                        _ => {}
                    }
                }
            }
        }
    }
}
