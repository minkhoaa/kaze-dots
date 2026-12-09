use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Instant;

use kaze_compositors::compositor_detect::{detect_from, CompositorKind};
use kaze_compositors::compositor_event_subscriptions::{Changes, Subscriptions};
use kaze_compositors::compositor_runtime::{LineProtocol, ReplyBoundary, Request};
use kaze_compositors::dwl::dwl_workspace_backend as dwl;
use kaze_compositors::ext_workspace::ext_workspace_backend as ext;
use kaze_compositors::hyprland::{
    hyprland_event_handler::Event, hyprland_runtime as hypr, hyprland_toplevel_mapping as mapping,
};
use kaze_compositors::kde::{kwin_active_window as kwin, kwin_workspace_backend as kde};
use kaze_compositors::labwc::labwc_workspace_backend as labwc;
use kaze_compositors::mango::mango_workspace_backend as mango;
use kaze_compositors::niri::{niri_event_handler, niri_runtime as niri};
use kaze_compositors::sway::{sway_runtime as sway, sway_workspace_backend as sway_workspace};
use kaze_compositors::umbriel::umbriel_event_handler;
use kaze_compositors::unix_socket::{READABLE, WRITABLE};
use kaze_compositors::workspace_alert_service::WorkspaceAlerts;
use kaze_compositors::workspace_backend::{Workspace, WorkspaceSnapshot};
use serde_json::json;

#[test]
fn compositor_environment_precedence() {
    let detected = detect_from(|key| match key {
        "UMBRIEL_SOCKET" => Some("/test/umbriel.sock".into()),
        "HYPRLAND_INSTANCE_SIGNATURE" => Some("sample".into()),
        "DESKTOP_SESSION" => Some("plasma".into()),
        _ => None,
    });
    assert_eq!(detected, CompositorKind::Umbriel);
    assert_eq!(
        detect_from(|key| (key == "XDG_CURRENT_DESKTOP").then(|| "KDE:Plasma".into())),
        CompositorKind::Kde
    );
}

#[test]
fn request_waits_for_complete_reply_and_times_out() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("request.sock");
    let listener = UnixListener::bind(&path)?;
    let mut request = Request::connect(&path, b"j/clients", ReplyBoundary::Eof, true)?;
    let (mut peer, _) = listener.accept()?;
    peer.set_nonblocking(true)?;
    assert!(request.dispatch(WRITABLE, Instant::now())?.is_none());
    let mut command = Vec::new();
    peer.read_to_end(&mut command)?;
    assert_eq!(command, b"j/clients");
    peer.write_all(b"[")?;
    assert!(request.dispatch(READABLE, Instant::now())?.is_none());
    peer.write_all(b"]")?;
    drop(peer);
    assert_eq!(
        request.dispatch(libc::POLLHUP, Instant::now())?,
        Some(b"[]".to_vec())
    );
    let (_, stream) = UnixStream::pair()?;
    let mut request = Request::from_stream(stream, b"cmd", ReplyBoundary::Line, false)?;
    assert_eq!(
        request
            .dispatch(0, request.deadline())
            .err()
            .map(|e| e.kind()),
        Some(io::ErrorKind::TimedOut)
    );
    Ok(())
}

#[test]
fn hyprland_preserves_typed_identity_and_applies_workspace_changes() -> io::Result<()> {
    use hypr::Query::*;
    let mut state = hypr::State::default();
    state.reply(Workspaces, br#"[{"type":"normal","address":"2","id":2,"name":"2","monitor":"DP-1"},{"type":"normal","address":"2","name":"named 2","monitor":"DP-1"}]"#)?;
    state.reply(Rules, br#"[{"workspaceString":"2","defaultName":"Work"},{"workspaceString":"5","persistent":true,"monitor":"DP-1"},{"workspaceString":"r[1-4]","persistent":true}]"#)?;
    state.reply(Monitors, br#"[{"name":"DP-1","focused":true,"dpmsStatus":true,"activeWorkspace":{"type":"normal","address":"2","id":2},"specialWorkspace":{"type":"special","address":"special:notes"}}]"#)?;
    state.reply(Clients, br#"[{"address":"0x0010","workspace":{"type":"normal","address":"2","id":2},"class":"test","title":"hello\nworld","focused":true}]"#)?;
    let current = &state.workspaces.snapshot;
    assert_eq!(
        current
            .workspaces
            .iter()
            .map(|w| w.id.as_str())
            .collect::<Vec<_>>(),
        vec!["name:2", "2", "5"]
    );
    assert_eq!(current.workspaces[1].name, "Work");
    assert!(current.workspaces[1].active && current.workspaces[1].occupied);
    assert_eq!(current.windows["10"].title, "hello world");
    assert_eq!(current.overlay_by_output["DP-1"], "special:notes");
    let before = current.clone();
    assert!(state
        .reply(Workspaces, br#"[{"id":2},{"type":"normal","address":"2"}]"#)
        .is_err());
    assert_eq!(state.workspaces.snapshot, before);
    let (changes, refresh) = state.handle_event(Event {
        name: "changeworkspaceid",
        data: "2,3,Three",
    });
    assert!(changes.contains(Changes::WINDOWS | Changes::WORKSPACES));
    assert!(refresh.is_empty());
    assert_eq!(state.workspaces.snapshot.windows["10"].workspace_key, "3");
    assert!(state.workspaces.snapshot.workspaces[1].active);
    assert_eq!(
        state.workspaces.activate("name:2", false).as_deref(),
        Some("dispatch workspace name:2")
    );
    Ok(())
}

#[test]
fn hyprland_socket2_buffers_partial_events_and_filters_keyboard() -> io::Result<()> {
    let (mut server, client) = UnixStream::pair()?;
    let mut runtime = hypr::Runtime::from_stream(client)?;
    runtime.state.reply(
        hypr::Query::Devices,
        br#"{"keyboards":[{"name":"primary","main":true,"active_keymap":"US"}]}"#,
    )?;
    server.write_all(b"activelayout>>other,CA\nactivelay")?;
    assert!(runtime.dispatch(READABLE)?.0.is_empty());
    server.write_all(b"out>>primary,GB\nfocusedmonv2>>DP-2,1\n")?;
    assert!(runtime
        .dispatch(READABLE)?
        .0
        .contains(Changes::KEYBOARD | Changes::OUTPUTS));
    assert_eq!(
        runtime
            .state
            .keyboard
            .layout
            .as_ref()
            .and_then(|s| s.current_name()),
        Some("GB")
    );
    drop(server);
    assert!(runtime
        .dispatch(libc::POLLHUP)?
        .0
        .contains(Changes::CONNECTION));
    assert!(runtime.state.keyboard.layout.is_none());
    Ok(())
}

#[test]
fn hyprland_mapping_joins_both_handles_by_exact_64_bit_address() {
    use mapping::ToplevelHandle::*;
    let mut state = mapping::ToplevelMapping::default();
    let update = state.sync([Wlr(11), Ext(11), Ext(12)]);
    assert_eq!(
        update
            .request
            .iter()
            .map(|r| r.manager_opcode())
            .collect::<Vec<_>>(),
        vec![1, 0, 0]
    );
    for req in &update.request[..2] {
        assert!(state
            .window_address(req.token, 0x1234_abcd, 0x4567_0100)
            .is_some());
    }
    let late = update.request[2].token;
    assert_eq!(state.wlr_handle("0x1234ABCD45670100"), Some(11));
    assert_eq!(state.ext_handle("1234abcd45670100"), Some(11));
    let update = state.sync([Ext(11)]);
    assert!(update.changed && update.request.is_empty());
    assert_eq!(update.destroy, vec![late]);
    assert!(state.window_address(late, 0, 1).is_none());
    assert_eq!(state.ext_handle("1234abcd45670100"), Some(11));
    assert_eq!(state.wlr_handle("1234abcd45670100"), None);
}

#[test]
fn hyprland_mapping_uses_protocol_constructors_and_destroys_one_shot_objects() {
    #[derive(Default)]
    struct Wire {
        requests: Vec<(u32, u16, &'static str, u32)>,
        destroyed: Vec<(u32, u16)>,
    }
    impl mapping::MappingWire for Wire {
        fn map(
            &mut self,
            manager: u32,
            opcode: u16,
            interface: &'static str,
            foreign: u32,
        ) -> Option<u32> {
            self.requests.push((manager, opcode, interface, foreign));
            Some(self.requests.len() as u32 + 20)
        }
        fn destroy(&mut self, object: u32, opcode: u16) {
            self.destroyed.push((object, opcode));
        }
    }
    let mut mapping = mapping::ToplevelMapping::default();
    let mut wire = mapping::MappingManager::new(4, Wire::default());
    let handles = [
        mapping::ToplevelHandle::Wlr(12),
        mapping::ToplevelHandle::Ext(19),
    ];
    assert!(!mapping.sync_protocol(&mut wire, handles));
    assert_eq!(
        wire.wire.requests,
        vec![
            (4, 1, mapping::HANDLE_INTERFACE, 12),
            (4, 0, mapping::HANDLE_INTERFACE, 19)
        ]
    );
    assert!(wire.event(&mut mapping, 21, 0, &[0x123, 0x456]));
    assert!(!wire.event(&mut mapping, 22, 1, &[]));
    assert_eq!(mapping.wlr_handle("12300000456"), Some(12));
    assert!(mapping.ext_handle("12300000456").is_none());
    mapping.cleanup_protocol(&mut wire);
    assert_eq!(wire.wire.destroyed, vec![(21, 0), (22, 0), (4, 2)]);
}

#[test]
fn sway_i3_framing_and_foreign_capture_identity() -> io::Result<()> {
    let frame = sway::frame(sway::WORKSPACE_EVENT, b"{}")?;
    let mut bytes = frame[..8].to_vec();
    assert!(sway::decode(&mut bytes)?.is_empty());
    bytes.extend_from_slice(&frame[8..]);
    bytes.extend(sway::frame(sway::GET_INPUTS, b"[]")?);
    assert_eq!(
        sway::decode(&mut bytes)?
            .iter()
            .map(|f| f.kind)
            .collect::<Vec<_>>(),
        vec![sway::WORKSPACE_EVENT, sway::GET_INPUTS]
    );
    assert!(bytes.is_empty());
    let mut tree = WorkspaceSnapshot::default();
    sway_workspace::load_workspaces(
        &mut tree,
        &json!([{"name":"dev","num":2,"output":"DP-1","visible":true}]),
    );
    sway_workspace::load_tree(
        &mut tree,
        &json!({"type":"output","name":"DP-1","nodes":[{"type":"workspace","name":"dev","floating_nodes":[
            {"type":"con","id":29,"window":100,"focused":true,"foreign_toplevel_identifier":"ext-120","window_properties":{"class":"Emacs"}}
        ]}]}),
    );
    assert!(tree.workspaces[0].occupied && tree.publishes_ext_identifier);
    assert_eq!(tree.focused_window.as_deref(), Some("29"));
    assert_eq!(tree.focused_ext_identifier.as_deref(), Some("ext-120"));
    assert_eq!(tree.windows["29"].app_id, "Emacs");
    Ok(())
}

#[test]
fn niri_subscribes_and_preserves_membership_during_drag() -> io::Result<()> {
    let (mut server, client) = UnixStream::pair()?;
    let mut runtime = niri::Runtime::from_stream(client)?;
    runtime.dispatch(WRITABLE)?;
    let mut bytes = [0; 14];
    server.set_nonblocking(true)?;
    server.read_exact(&mut bytes)?;
    assert_eq!(&bytes, b"\"EventStream\"\n");
    server.write_all(b"{\"Ok\":\"Handled\"}\n{\"WorkspacesChanged\":{\"workspaces\":[{\"id\":5,\"idx\":1,\"output\":\"DP-1\",\"is_focused\":true}]}}\n")?;
    assert!(runtime
        .dispatch(READABLE)?
        .contains(Changes::CONNECTION | Changes::WORKSPACES | Changes::OUTPUTS));
    let state = &mut runtime.state;
    state.event(
        "WindowOpenedOrChanged",
        &json!({"window":{"id":10,"workspace_id":5,"app_id":"term","is_focused":true}}),
    );
    state.event(
        "WindowOpenedOrChanged",
        &json!({"window":{"id":10,"workspace_id":null,"title":"dragging"}}),
    );
    assert!(state.workspaces.workspaces[0].occupied);
    assert_eq!(state.workspaces.windows["10"].workspace_key, "5");
    state.event("WindowClosed", &json!({"id":10}));
    assert!(state.workspaces.focused_window.is_none());
    assert!(!state.workspaces.workspaces[0].occupied);
    Ok(())
}

#[test]
fn platform_dispatches_event_and_request_fds_without_a_display() -> io::Result<()> {
    use kaze_compositors::compositor_platform::{Endpoint, Platform};
    use std::os::fd::AsRawFd;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("niri.sock");
    let listener = UnixListener::bind(&path)?;
    let mut platform = Platform::new(CompositorKind::Niri);
    platform.connect(Endpoint::Niri(path))?;
    let (mut events, _) = listener.accept()?;
    let (mut query, _) = listener.accept()?;
    events.set_nonblocking(true)?;
    query.set_nonblocking(true)?;
    let dispatch = |platform: &mut Platform, ready: i16| {
        let fds: Vec<_> = platform
            .poll_sources()
            .map(|(fd, events)| libc::pollfd {
                fd: fd.as_raw_fd(),
                events,
                revents: ready & events,
            })
            .collect();
        platform.dispatch(&fds, Instant::now())
    };
    assert!(platform.deadline().is_some());
    dispatch(&mut platform, WRITABLE);
    let mut subscribe = [0; 14];
    events.read_exact(&mut subscribe)?;
    assert_eq!(&subscribe, b"\"EventStream\"\n");
    let mut command = [0; 18];
    query.read_exact(&mut command)?;
    assert_eq!(&command, b"\"KeyboardLayouts\"\n");
    query.write_all(b"{\"Ok\":{\"KeyboardLayouts\":{\"names\":[\"US\"],\"current_idx\":0}}}\n")?;
    events.write_all(b"{\"Ok\":\"Handled\"}\n")?;
    let changes = dispatch(&mut platform, READABLE);
    assert!(changes.contains(Changes::CONNECTION | Changes::KEYBOARD));
    assert_eq!(
        platform.keyboard().and_then(|kb| kb.current_name()),
        Some("US")
    );
    assert!(platform.deadline().is_none());
    drop(events);
    assert!(dispatch(&mut platform, READABLE).contains(Changes::CONNECTION));
    assert!(platform.keyboard().is_none());
    assert!(platform.deadline().is_some());
    Ok(())
}

#[test]
fn niri_overview_layout_and_refusal() -> io::Result<()> {
    let mut state = niri_event_handler::State::default();
    assert!(state
        .receive(r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#)?
        .contains(Changes::OVERVIEW));
    assert_eq!(state.workspaces.overview, Some(true));
    state.receive(
        r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["US","DE"],"current_idx":0}}}"#,
    )?;
    state.receive(r#"{"KeyboardLayoutSwitched":{"idx":1}}"#)?;
    assert_eq!(
        state
            .keyboard
            .as_ref()
            .and_then(|layout| layout.current_name()),
        Some("DE")
    );
    assert!(state.receive(r#"{"Err":"no"}"#).is_err());
    Ok(())
}

#[test]
fn umbriel_snapshot_preserves_exact_state_and_rejects_bad_occupancy() -> io::Result<()> {
    let mut state = umbriel_event_handler::State::default();
    state.receive(r#"{"event":"workspaces","data":[{"id":"DP-1:2","occupied":true,"focused":true,"output":"DP-1"}]}"#)?;
    state.receive(r#"{"event":"workspaces","data":[{"id":"bad","occupied":3}]}"#)?;
    assert!(state.occupied.contains("DP-1:2"));
    state.receive(r#"{"event":"windows","data":[{"id":"w1","workspace":"DP-1:2","active":true,"minimized":false,"minimizable":true},{"id":"w2","scratchpad":"notes","visible":true,"output":"DP-1"}]}"#)?;
    assert_eq!(state.windows.focused.as_deref(), Some("w1"));
    assert!(state.windows.visible_scratchpad.contains("DP-1"));
    assert_eq!(state.windows.workspace_windows(&[], None).len(), 1);
    state.receive(r#"{"event":"windows","data":false}"#)?;
    assert!(state.windows.entries["w1"].minimize_state.is_none());
    Ok(())
}

#[test]
fn mango_projects_clients_to_all_tags() -> io::Result<()> {
    let mut state = mango::State::default();
    state.receive(r#"{"monitors":[{"name":"DP-1","active":true,"active_client":{"id":42},"active_tags":[1,2,3],"tags":[{"index":1},{"index":2},{"index":3}]}]}"#)?;
    state.load_clients(&json!({"clients":[{"id":42,"appid":"test","monitor":"DP-1","tags":[1,3],"is_focused":true}]}));
    assert_eq!(
        state
            .workspaces(None)
            .iter()
            .map(|w| w.active)
            .collect::<Vec<_>>(),
        vec![true, false, true]
    );
    assert_eq!(
        state
            .windows(None)
            .iter()
            .map(|w| w.workspace_key.as_str())
            .collect::<Vec<_>>(),
        vec!["1", "3"]
    );
    assert_eq!(
        mango::activate("3", Some("DP-1")).as_deref(),
        Some("dispatch viewcrossmon,3,DP-1")
    );
    Ok(())
}

#[test]
fn ext_workspace_batches_and_selects_by_output() {
    let mut backend = ext::Backend::default();
    backend.bind();
    for (group, output, handle) in [(10, 100, 101), (20, 200, 201)] {
        backend.event(ext::Event::Group(group));
        backend.event(ext::Event::OutputEnter(group, output));
        backend.event(ext::Event::Workspace(handle));
        backend.event(ext::Event::WorkspaceEnter(group, handle));
        backend.event(ext::Event::Id(handle, "1".into()));
        backend.event(ext::Event::Name(handle, format!("output {output}")));
        backend.event(ext::Event::Coordinates(handle, vec![1, 0]));
        backend.event(ext::Event::State(handle, 3));
    }
    assert!(backend.workspaces(None).is_empty());
    assert_eq!(backend.event(ext::Event::Done), (true, None));
    let ws = &backend.workspaces(Some(200))[0];
    assert!(ws.active && ws.urgent);
    assert_eq!(
        backend.activate(Some(200), ws),
        Some([ext::Request::Activate(201), ext::Request::Commit])
    );
}

#[test]
fn dwl_frames_tags_and_switches_selected_output() {
    let mut backend = dwl::Backend::default();
    backend.tag_count(3);
    backend.add_output(1, "DP-1".into(), 11);
    backend.add_output(2, "DP-2".into(), 22);
    backend.event(11, dwl::Event::Active(true));
    backend.event(
        11,
        dwl::Event::Tag {
            index: 1,
            flags: 3,
            clients: 4,
        },
    );
    assert!(!backend.workspaces(Some(1))[1].occupied);
    assert!(backend.event(11, dwl::Event::Frame));
    assert_eq!(backend.selected_output(), Some(1));
    assert!(backend.workspaces(None)[1].occupied);
    backend.event(22, dwl::Event::Active(true));
    backend.event(22, dwl::Event::Frame);
    assert_eq!(backend.selected_output(), Some(2));
    let request = backend.activate(None, &backend.workspaces(None)[2]);
    assert_eq!(
        request,
        Some(dwl::SetTags {
            handle: 22,
            mask: 4,
            toggle_tagset: 0
        })
    );
}

#[test]
fn labwc_keeps_last_known_workspace_until_focus_confirms_move() {
    let mut backend = labwc::Backend::default();
    let mut list = vec![
        Workspace {
            id: "1: dev".into(),
            active: true,
            ..Default::default()
        },
        Workspace {
            id: "2".into(),
            ..Default::default()
        },
    ];
    let mut windows = vec![labwc::Toplevel {
        handle: 1,
        mapped: true,
        activated: true,
        minimized: false,
        app_id: "test".into(),
        title: "test".into(),
    }];
    assert!(backend.sync(&list, &windows));
    list[0].active = false;
    list[1].active = true;
    windows[0].activated = false;
    assert!(!backend.sync(&list, &windows));
    backend.apply(&mut list);
    assert!(list[0].occupied && !list[1].occupied);
    windows[0].activated = true;
    assert!(backend.sync(&list, &windows));
    backend.apply(&mut list);
    assert!(!list[0].occupied && list[1].occupied);
}

#[test]
fn kwin_desktop_grid_and_window_snapshot() {
    let mut backend = kde::Backend::default();
    backend.bind(4);
    backend.rows(2);
    for i in 0..4 {
        let id = format!("uuid-{i}");
        assert_eq!(
            backend.created(&id, i),
            Some(kde::Request::GetDesktop(id.clone()))
        );
        assert!(backend.bind_desktop(&id, u64::from(i) + 1));
    }
    backend.output_entered(1, "DP-1");
    backend.output_entered(2, "DP-1");
    let workspaces = backend.workspaces(Some("DP-1"));
    assert_eq!(
        workspaces.iter().find(|w| w.active).map(|w| w.id.as_str()),
        Some("uuid-1")
    );
    assert_eq!(
        backend.activate("uuid-2", Some("DP-1")),
        Some(kde::Request::EnterOutput(3, "DP-1".into()))
    );
    let mut state = kwin::ActiveWindow::default();
    assert!(state.notify_windows("w1\x1eTerm\x1eHello\x1euuid-1,uuid-2\x1eDP-1\x1efalse\x1etrue"));
    assert_eq!(state.windows(Some("DP-1")).len(), 2);
    assert!(state.windows(Some("DP-2")).is_empty());
    assert!(!state.notify_active("Kaze Shell", "kaze-shell", "id"));
}

#[test]
fn workspace_alerts_and_subscriptions_have_independent_state() {
    use std::{cell::RefCell, rc::Rc};
    let events = Rc::new(RefCell::new(Vec::new()));
    let capture = events.clone();
    let mut subscriptions = Subscriptions::default();
    let id = subscriptions.subscribe(Changes::WINDOWS, move |event| {
        capture.borrow_mut().push(event)
    });
    subscriptions.notify(Changes::WORKSPACES | Changes::WINDOWS);
    assert!(subscriptions.unsubscribe(id));
    subscriptions.notify(Changes::WINDOWS);
    assert_eq!(*events.borrow(), vec![Changes::WINDOWS]);
    let mut alerts = WorkspaceAlerts::default();
    let mut list = [Workspace {
        id: "dev".into(),
        index: 1,
        ..Default::default()
    }];
    assert!(alerts.add("1"));
    alerts.apply(&mut list);
    assert!(list[0].urgent);
    list[0].active = true;
    assert_eq!(alerts.clear_active(&list), 1);
}

#[test]
fn kwin_dbus_object_path_is_spec_compliant_and_matches_script() {
    assert!(kwin::PATH.starts_with('/'));
    assert!(!kwin::PATH.ends_with('/'));
    assert!(kwin::PATH
        .split('/')
        .skip(1)
        .all(|segment| !segment.is_empty()
            && segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')));
    assert!(kwin::SCRIPT.contains(&format!("const path = '{}';", kwin::PATH)));
}

#[test]
fn socket_pollerr_with_zero_so_error_returns_err_and_non_utf8_lines_survive() -> io::Result<()> {
    let (_server, client) = UnixStream::pair()?;
    let mut socket = kaze_compositors::unix_socket::Socket::from_stream(client)?;
    assert!(socket.dispatch(libc::POLLERR).is_err());

    let (mut server, client) = UnixStream::pair()?;
    let mut stream = kaze_compositors::compositor_runtime::EventStream::from_stream(client, b"")?;
    server.write_all(b"openwindow>>10,1,term,bad\xfftitle\r\nactivewindowv2>>10\n")?;
    let batch = stream.dispatch_lines(READABLE)?;
    assert_eq!(batch.messages.len(), 2);
    assert!(batch.messages[0].starts_with("openwindow>>10,1,term,bad"));
    assert_eq!(batch.messages[1], "activewindowv2>>10");
    Ok(())
}

#[test]
fn hyprland_destroyworkspace_clears_stale_focused_window_and_platform_reconnect_reports_connection(
) -> io::Result<()> {
    use hypr::Query::*;
    let mut state = hypr::State::default();
    state.reply(
        Workspaces,
        br#"[{"id":1,"name":"1","monitor":"DP-1"},{"id":2,"name":"2","monitor":"DP-1"}]"#,
    )?;
    state.reply(
        Clients,
        br#"[{"address":"0x0010","workspace":{"id":2,"name":"2"},"class":"term","title":"t","focused":true}]"#,
    )?;
    assert_eq!(
        state.workspaces.snapshot.focused_window.as_deref(),
        Some("10")
    );
    let (changes, _) = state.handle_event(Event {
        name: "destroyworkspacev2",
        data: "2,2",
    });
    assert!(changes.contains(Changes::WINDOWS | Changes::WORKSPACES));
    assert_eq!(state.workspaces.snapshot.focused_window, None);

    use kaze_compositors::compositor_platform::{Endpoint, Platform};
    use std::os::fd::AsRawFd;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("niri-reconnect.sock");
    let listener = UnixListener::bind(&path)?;
    let mut platform = Platform::new(CompositorKind::Niri);
    platform.connect(Endpoint::Niri(path))?;
    let (events, _) = listener.accept()?;
    let (_query, _) = listener.accept()?;
    drop(events);
    let fds: Vec<_> = platform
        .poll_sources()
        .map(|(fd, events)| libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: READABLE,
        })
        .collect();
    let now = Instant::now();
    assert!(platform.dispatch(&fds, now).contains(Changes::CONNECTION));
    assert!(!platform.is_connected());
    let deadline = platform.deadline().expect("reconnect deadline");
    let reconnected = platform.dispatch(&[], deadline);
    assert!(platform.is_connected());
    assert!(reconnected.contains(Changes::CONNECTION));
    Ok(())
}

#[test]
fn hyprland_destroyworkspace_clears_active_and_overlay_kwin_escapes_separators_and_reconnect_notifies_once(
) -> io::Result<()> {
    use hypr::Query::*;
    let mut state = hypr::State::default();
    state.reply(
        Workspaces,
        br#"[{"id":1,"name":"1","monitor":"DP-1"},{"id":2,"name":"2","monitor":"DP-1"},{"id":-98,"name":"special:scratch","monitor":"DP-1"}]"#,
    )?;
    state.reply(
        Monitors,
        br#"[{"name":"DP-1","focused":true,"activeWorkspace":{"id":2,"name":"2"},"specialWorkspace":{"id":-98,"name":"special:scratch"}}]"#,
    )?;
    assert_eq!(
        state.workspaces.active.get("DP-1").map(String::as_str),
        Some("2")
    );
    assert_eq!(
        state
            .workspaces
            .snapshot
            .overlay_by_output
            .get("DP-1")
            .map(String::as_str),
        Some("-98")
    );
    let _ = state.handle_event(Event {
        name: "destroyworkspacev2",
        data: "2,2",
    });
    assert!(!state.workspaces.active.contains_key("DP-1"));
    let _ = state.handle_event(Event {
        name: "destroyworkspacev2",
        data: "-98,special:scratch",
    });
    assert!(!state
        .workspaces
        .snapshot
        .overlay_by_output
        .contains_key("DP-1"));

    let script = kwin::action_script(
        "",
        "term",
        "bad\u{2028}line\u{2029}sep",
        kwin::WindowAction::Focus,
    )
    .expect("action script");
    assert!(!script.contains('\u{2028}'));
    assert!(!script.contains('\u{2029}'));
    assert!(script.contains("\\u2028"));
    assert!(script.contains("\\u2029"));

    use kaze_compositors::compositor_platform::{Endpoint, Platform};
    use std::os::fd::AsRawFd;
    use std::sync::{Arc, Mutex};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("niri-sub-order.sock");
    let listener = UnixListener::bind(&path)?;
    let mut platform = Platform::new(CompositorKind::Niri);
    let seen = Arc::new(Mutex::new(Vec::<Changes>::new()));
    let sink = Arc::clone(&seen);
    let _sub = platform.subscriptions.subscribe(Changes::all(), move |ch| {
        sink.lock().expect("seen").push(ch);
    });
    platform.connect(Endpoint::Niri(path))?;
    let (events, _) = listener.accept()?;
    let (_query, _) = listener.accept()?;
    seen.lock().expect("seen").clear();

    drop(events);
    let fds: Vec<_> = platform
        .poll_sources()
        .map(|(fd, events)| libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: READABLE,
        })
        .collect();
    let now = Instant::now();
    let _ = platform.dispatch(&fds, now);
    assert_eq!(seen.lock().expect("seen").len(), 1);
    assert!(seen.lock().expect("seen")[0].contains(Changes::CONNECTION));
    seen.lock().expect("seen").clear();

    let deadline = platform.deadline().expect("reconnect deadline");
    let reconnected = platform.dispatch(&[], deadline);
    assert!(reconnected.contains(Changes::CONNECTION));
    assert_eq!(
        seen.lock().expect("seen").as_slice(),
        &[Changes::CONNECTION]
    );
    Ok(())
}
