use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::ExtWorkspaceManagerV1;

use super::protocols::{
    dwl::zdwl_ipc_manager_v2::ZdwlIpcManagerV2,
    kde::org_kde_plasma_virtual_desktop_management::OrgKdePlasmaVirtualDesktopManagement,
    toplevel_mapping::hyprland_toplevel_mapping_manager_v1::HyprlandToplevelMappingManagerV1,
};

super::global_group!(CompositorGlobals {
    ext_workspace_manager: ExtWorkspaceManagerV1 => 1..=1, ExtWorkspaceManagerV1::stop;
    kde_virtual_desktop_manager: OrgKdePlasmaVirtualDesktopManagement => 1..=4, |_: &OrgKdePlasmaVirtualDesktopManagement| {};
    dwl_ipc_manager: ZdwlIpcManagerV2 => 2..=2, ZdwlIpcManagerV2::release;
    hyprland_toplevel_mapping_manager: HyprlandToplevelMappingManagerV1 => 1..=1, HyprlandToplevelMappingManagerV1::destroy;
});
