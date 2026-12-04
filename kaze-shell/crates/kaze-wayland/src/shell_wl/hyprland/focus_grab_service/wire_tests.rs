use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

use super::*;
use crate::{
    core_wl::{
        surface::SurfaceProtocolCommand,
        wayland_connection::{ConnectionPurpose, WaylandConnection},
    },
    shell_wl::{state::ShellWayland, wayland_protocol_policy::CompositorKind},
};

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_ne_bytes)
}

fn request(peer: &mut UnixStream) -> (u32, u16, Vec<u8>) {
    let mut header = [0; 8];
    peer.read_exact(&mut header).expect("wire request header");
    let mut header = words(&header);
    let sender = header.next().expect("sender");
    let size_and_opcode = header.next().expect("size and opcode");
    let mut body = vec![0; (size_and_opcode >> 16) as usize - 8];
    peer.read_exact(&mut body).expect("wire request arguments");
    (sender, size_and_opcode as u16, body)
}

fn send_event(peer: &mut UnixStream, object: u32, opcode: u16, args: &[u8]) {
    peer.write_all(&object.to_ne_bytes()).expect("sender");
    let header = ((args.len() as u32 + 8) << 16) | u32::from(opcode);
    peer.write_all(&header.to_ne_bytes()).expect("event header");
    peer.write_all(args).expect("event arguments");
}

fn announce(peer: &mut UnixStream, registry: u32, name: u32, interface: &str, version: u32) {
    let len = interface.len() + 1;
    let mut data = name.to_ne_bytes().to_vec();
    data.extend_from_slice(&(len as u32).to_ne_bytes());
    data.extend_from_slice(interface.as_bytes());
    data.resize(8 + len.next_multiple_of(4), 0);
    data.extend_from_slice(&version.to_ne_bytes());
    send_event(peer, registry, 0, &data);
}

#[test]
fn focus_grab_requests_and_cleared_event_round_trip_over_socket_pair() {
    let (client, mut peer) = UnixStream::pair().expect("socket pair");
    peer.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("mock peer timeout");
    let connection = Connection::from_socket(client).expect("client connection");
    let mut core =
        WaylandConnection::from_connection(connection.clone(), ConnectionPurpose::Primary);
    let mut shell = ShellWayland::new(&core, CompositorKind::Hyprland).expect("shell queue");
    connection.flush().expect("flush registry request");
    let (sender, op, body) = request(&mut peer);
    assert_eq!((sender, op), (1, 1));
    let registry = words(&body).next().expect("registry id");
    announce(&mut peer, registry, 20, "wl_compositor", 4);
    announce(&mut peer, registry, 21, "hyprland_focus_grab_manager_v1", 1);
    connection
        .prepare_read()
        .expect("begin read")
        .read()
        .expect("read globals");
    core.dispatch_pending().expect("dispatch globals");
    shell.synchronize(&mut core);
    connection.flush().expect("flush binds");
    let (_, _, body) = request(&mut peer);
    let compositor = words(&body).last().expect("compositor id");
    let (_, _, body) = request(&mut peer);
    let manager = words(&body).last().expect("focus grab manager id");
    let surface = core.allocate_surface_id();
    core.wire_surface_commands([SurfaceProtocolCommand::CreateSurface(surface)])
        .expect("create surface");
    let surface = core.live_surface(surface).expect("surface proxy");
    let grab = shell
        .state
        .focus_grab
        .create_grab(&shell.queue_handle())
        .expect("focus grab");
    let cleared = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let notify = Arc::clone(&cleared);
    grab.set_on_cleared(move || notify.store(true, std::sync::atomic::Ordering::Relaxed));
    grab.add_surface(surface);
    grab.commit();
    grab.remove_surface(surface);
    grab.commit();
    connection.flush().expect("flush focus requests");
    let (sender, op, body) = request(&mut peer);
    assert_eq!((sender, op), (compositor, 0));
    let surface_id = words(&body).next().expect("surface id");
    let (sender, op, body) = request(&mut peer);
    assert_eq!((sender, op), (manager, 0));
    let grab_id = words(&body).next().expect("grab id");
    assert_eq!(
        request(&mut peer),
        (grab_id, 0, surface_id.to_ne_bytes().to_vec())
    );
    assert_eq!(request(&mut peer), (grab_id, 2, Vec::new()));
    assert_eq!(
        request(&mut peer),
        (grab_id, 1, surface_id.to_ne_bytes().to_vec())
    );
    assert_eq!(request(&mut peer), (grab_id, 2, Vec::new()));
    send_event(&mut peer, grab_id, 0, &[]);
    connection
        .prepare_read()
        .expect("begin read")
        .read()
        .expect("read cleared");
    shell.dispatch_pending().expect("dispatch cleared");
    assert!(grab.is_cleared());
    assert!(cleared.load(std::sync::atomic::Ordering::Relaxed));
    drop(grab);
    shell.state.focus_grab.release_globals();
    connection.flush().expect("flush destructors");
    assert_eq!(request(&mut peer), (grab_id, 3, Vec::new()));
    assert_eq!(request(&mut peer), (manager, 1, Vec::new()));
}
