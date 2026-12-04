use wayland_client::{
    protocol::{wl_output::WlOutput, wl_registry::WlRegistry},
    Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1 as ExtHandle,
    ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1 as WlrHandle,
    zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
};

use super::{
    bind,
    ext_foreign_toplevels::WaylandExtForeignToplevels,
    wayland_protocol_policy::{should_bind_ext_foreign_toplevel_list, CompositorKind},
    wayland_toplevels::{matches_app_id, Toplevel, ToplevelProperties, WaylandToplevels},
};
use crate::core_wl::wayland_extension::AdvertisedGlobal;

#[derive(Default)]
pub struct ForeignToplevels {
    pub wlr: WaylandToplevels,
    pub ext: WaylandExtForeignToplevels,
    compositor: CompositorKind,
}

pub enum ToplevelInfo<'a> {
    Wlr(&'a Toplevel<WlrHandle>),
    Ext(&'a Toplevel<ExtHandle>),
}

impl ToplevelInfo<'_> {
    pub fn properties(&self) -> &ToplevelProperties {
        match self {
            Self::Wlr(window) => &window.properties,
            Self::Ext(window) => &window.properties,
        }
    }

    pub fn app_id(&self) -> &str {
        let properties = self.properties();
        if matches!(self, Self::Wlr(_))
            && properties.app_id.is_empty()
            && properties.title == "Kaze Shell Settings"
        {
            "dev.kaze.Kaze Shell"
        } else {
            &properties.app_id
        }
    }

    pub fn identity(&self) -> String {
        match self {
            Self::Wlr(window) => format!("wlr:{}", window.handle.id().protocol_id()),
            Self::Ext(window) => window.properties.identifier.clone(),
        }
    }
}

impl ForeignToplevels {
    pub fn bind<
        S: Dispatch<ExtForeignToplevelListV1, ()>
            + Dispatch<ZwlrForeignToplevelManagerV1, ()>
            + 'static,
    >(
        &mut self,
        registry: &WlRegistry,
        globals: &[AdvertisedGlobal],
        queue: &QueueHandle<S>,
        compositor: CompositorKind,
    ) {
        self.compositor = compositor;
        if !self.wlr.is_bound() {
            self.wlr.manager = bind(registry, globals, queue, 1, 3);
        }
        if !self.ext.is_bound() && should_bind_ext_foreign_toplevel_list(compositor) {
            self.ext.list = bind(registry, globals, queue, 1, 1);
        }
    }

    pub fn windows<'a>(
        &'a self,
        output: Option<&'a WlOutput>,
    ) -> impl Iterator<Item = ToplevelInfo<'a>> {
        let ext =
            self.compositor == CompositorKind::Kde && self.ext.is_bound() && !self.wlr.is_bound();
        self.wlr
            .windows()
            .filter(move |item| !ext && item.properties.matches_output(output))
            .map(ToplevelInfo::Wlr)
            .chain(
                self.ext
                    .windows()
                    .filter(move |_| ext)
                    .map(ToplevelInfo::Ext),
            )
    }

    pub fn running_app_ids<'a>(&'a self, output: Option<&'a WlOutput>) -> Vec<String> {
        self.windows(output)
            .filter_map(|item| {
                let id = item.app_id();
                (!id.is_empty()).then(|| id.to_owned())
            })
            .collect()
    }

    pub fn windows_for_app<'a>(
        &'a self,
        id: &str,
        class: &str,
        output: Option<&'a WlOutput>,
    ) -> Vec<ToplevelInfo<'a>> {
        self.windows(output)
            .filter(|item| matches_app_id(item.app_id(), id, class))
            .collect()
    }

    pub fn windows_without_app_id<'a>(
        &'a self,
        output: Option<&'a WlOutput>,
    ) -> Vec<ToplevelInfo<'a>> {
        self.windows(output)
            .filter(|item| item.app_id().is_empty())
            .collect()
    }

    pub fn release_globals(&mut self) {
        self.wlr.cleanup();
        self.ext.cleanup();
    }
}
