use kaze_render::{scene::RenderCommand, SoftwareRenderer};
use kaze_shell_wayland::{
    compute_buffer_damage_rect, draw_bridge::ui_draw_list_to_scene, reset_lost_capability_state,
    resolve_configure_size, scaled_buffer_size, tessellate_blur_rects, Anchor, CursorShape,
    KeyboardMode, LayerRole, PopupSpec, ScrollMeta, ScrollSource, SurfaceSpec, WaylandPresenter,
};
use kaze_theme::color::RgbaColor;
use kaze_ui::{
    input::{InputEvent, TextEvent},
    DrawCommand, DrawList, Rect,
};
use std::{
    collections::HashMap,
    env,
    io::{Read, Write},
    os::fd::RawFd,
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use xkbcommon::xkb;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn spec() -> SurfaceSpec {
    SurfaceSpec {
        id: "bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: kaze_shell_wayland::KeyboardMode::None,
        input_rect: None,
    }
}

#[test]
fn validates_stretch_anchor_and_clamps_geometry() {
    let value = spec();
    assert!(value.validate().is_ok());
    assert_eq!(value.clamped_geometry(40000, 36), (16384, 36));
    let mut invalid = value;
    invalid.anchor = Anchor::TOP;
    assert!(invalid.validate().is_err());
    invalid.anchor = Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT;
    assert!(invalid.validate().is_err());
    invalid.anchor = Anchor::TOP | Anchor::LEFT | Anchor::RIGHT;
    invalid.exclusive_zone = -2;
    assert!(invalid.validate().is_err());
}

#[test]
fn draw_bridge_rasterizes_draw_list_into_memfd_storage() {
    let mut list = DrawList::default();
    list.push(DrawCommand::FillRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 12.0,
            height: 8.0,
        },
        color: RgbaColor::rgba(1.0, 0.2, 0.1, 1.0),
        radius: 0.0,
    });
    let scene = ui_draw_list_to_scene(&list, 12, 8);
    assert_eq!(scene.commands.len(), 1);
    let pixels = SoftwareRenderer::new(1.0)
        .render_argb8888(&scene, None)
        .expect("render reference pixels");
    assert!(pixels.iter().any(|pixel| *pixel != 0));
    let mut buffer = kaze_shell_wayland::shm_pool::ShmSlot::new(12, 8).expect("shm slot");
    buffer.render(&scene, 1.0).expect("render to memfd");
    assert_eq!(buffer.byte_len(), pixels.len());
    assert_eq!(buffer.read_bytes().expect("read rendered pixels"), pixels);
}

#[test]
fn draw_bridge_translates_icons_and_images() {
    let mut list = DrawList::default();
    let bounds = Rect {
        x: 2.0,
        y: 3.0,
        width: 16.0,
        height: 16.0,
    };
    list.push(DrawCommand::Icon {
        rect: bounds,
        name: "search".to_owned(),
        color: RgbaColor::rgba(1.0, 1.0, 1.0, 1.0),
    });
    list.push(DrawCommand::Image {
        rect: bounds,
        source: "kaze-shell.svg".to_owned(),
    });
    let scene = ui_draw_list_to_scene(&list, 24, 24);
    assert!(matches!(
        scene.commands.first(),
        Some(RenderCommand::Glyph { name, .. }) if name == "search"
    ));
    assert!(matches!(
        scene.commands.get(1),
        Some(RenderCommand::Image { .. })
    ));
}

#[test]
fn configure_zero_uses_requested_defaults_and_nonzero_dimensions() {
    assert_eq!(resolve_configure_size(0, 0, 800, 40), (800, 40));
    assert_eq!(resolve_configure_size(0, 20, 0, 40), (1, 20));
}

#[test]
fn output_scale_scales_buffer_pixels_without_changing_logical_size() {
    assert_eq!(scaled_buffer_size(800, 40, 2), Some((1600, 80)));
    assert_eq!(scaled_buffer_size(u32::MAX, 2, 2), None);
}

#[test]
fn shm_rejects_allocations_over_byte_limit() {
    assert!(kaze_shell_wayland::shm_pool::ShmSlot::new(4097, 4096).is_err());
}

#[test]
fn capability_loss_clears_matching_input_state() {
    let mut pointer_focus = Some("bar".to_owned());
    let mut keyboard_focus = Some("panel".to_owned());
    let mut repeat_rate = 25;
    let mut repeat_delay = 600;
    reset_lost_capability_state(
        &mut pointer_focus,
        &mut keyboard_focus,
        &mut repeat_rate,
        &mut repeat_delay,
        false,
        true,
    );
    assert_eq!(pointer_focus, None);
    assert_eq!(keyboard_focus.as_deref(), Some("panel"));
    assert_eq!((repeat_rate, repeat_delay), (25, 600));
    reset_lost_capability_state(
        &mut pointer_focus,
        &mut keyboard_focus,
        &mut repeat_rate,
        &mut repeat_delay,
        true,
        false,
    );
    assert_eq!(keyboard_focus, None);
    assert_eq!((repeat_rate, repeat_delay), (0, 0));
}

#[test]
fn connect_fails_cleanly_for_missing_display() {
    let _guard = ENV_LOCK.lock();
    if let Ok(_guard) = _guard {
        let prior = env::var_os("WAYLAND_DISPLAY");
        env::set_var("WAYLAND_DISPLAY", "/tmp/kaze-no-such-wayland-display");
        assert!(WaylandPresenter::connect().is_err());
        if let Some(value) = prior {
            env::set_var("WAYLAND_DISPLAY", value);
        } else {
            env::remove_var("WAYLAND_DISPLAY");
        }
    }
}

#[derive(Clone, Debug)]
struct WireMessage {
    sender: u32,
    iface: String,
    opcode: u16,
    body: Vec<u8>,
}

fn wire_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&chunk| u32::from_ne_bytes(chunk))
        .collect()
}

fn wire_read_str(body: &[u8], offset: usize) -> (String, usize) {
    let len = u32::from_ne_bytes([
        body[offset],
        body[offset + 1],
        body[offset + 2],
        body[offset + 3],
    ]) as usize;
    let start = offset + 4;
    let text = String::from_utf8_lossy(&body[start..start + len.saturating_sub(1)]).into_owned();
    let next = start + len.next_multiple_of(4);
    (text, next)
}

fn wire_push_str(buf: &mut Vec<u8>, s: &str) {
    let len = s.len() + 1;
    buf.extend_from_slice(&(len as u32).to_ne_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.resize(buf.len() + (len.next_multiple_of(4) - s.len()), 0);
}

fn wire_send_event(peer: &mut UnixStream, object: u32, opcode: u16, args: &[u8]) {
    let mut pkt = Vec::with_capacity(8 + args.len());
    pkt.extend_from_slice(&object.to_ne_bytes());
    let header = ((args.len() as u32 + 8) << 16) | u32::from(opcode);
    pkt.extend_from_slice(&header.to_ne_bytes());
    pkt.extend_from_slice(args);
    let _ = peer.write_all(&pkt);
    let _ = peer.flush();
}

fn wire_send_event_with_fd(peer: &UnixStream, object: u32, opcode: u16, args: &[u8], fd: RawFd) {
    use std::os::fd::AsRawFd;
    let mut pkt = Vec::with_capacity(8 + args.len());
    pkt.extend_from_slice(&object.to_ne_bytes());
    let header = ((args.len() as u32 + 8) << 16) | u32::from(opcode);
    pkt.extend_from_slice(&header.to_ne_bytes());
    pkt.extend_from_slice(args);
    let mut iov = libc::iovec {
        iov_base: pkt.as_mut_ptr().cast(),
        iov_len: pkt.len(),
    };
    let mut cbuf = [0u8; 64];
    let cmsg_len = unsafe { libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) } as usize;
    let cmsg_space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf.as_mut_ptr().cast();
    msg.msg_controllen = cmsg_space as _;
    unsafe {
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        if !cmsg.is_null() {
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = cmsg_len as _;
            std::ptr::copy_nonoverlapping(
                &fd as *const RawFd as *const u8,
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
        }
        let _ = libc::sendmsg(peer.as_raw_fd(), &msg, 0);
    }
}

struct MockServer {
    peer_writer: Arc<Mutex<UnixStream>>,
    objects: Arc<Mutex<HashMap<u32, String>>>,
    log: Arc<Mutex<Vec<WireMessage>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start() -> (WaylandPresenter, Self) {
        Self::start_with_options(true, false)
    }

    fn start_with_options(
        advertise_fractional_scale: bool,
        second_output: bool,
    ) -> (WaylandPresenter, Self) {
        Self::start_with_config(advertise_fractional_scale, second_output, 4, false)
    }

    fn start_with_config(
        advertise_fractional_scale: bool,
        second_output: bool,
        layer_shell_version: u32,
        advertise_text_input: bool,
    ) -> (WaylandPresenter, Self) {
        let (client, mut peer) = UnixStream::pair().expect("unix socket pair");
        let _ = peer.set_read_timeout(Some(Duration::from_millis(20)));
        let peer_writer = Arc::new(Mutex::new(peer.try_clone().expect("clone peer")));
        let objects = Arc::new(Mutex::new(HashMap::from([(1u32, "wl_display".to_owned())])));
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let writer_ref = Arc::clone(&peer_writer);
        let objects_ref = Arc::clone(&objects);
        let log_ref = Arc::clone(&log);
        let stop_ref = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut next_serial = 100u32;
            let mut layer_sizes: HashMap<u32, (u32, u32)> = HashMap::new();
            let mut layer_surfaces: HashMap<u32, u32> = HashMap::new();
            let mut layer_dirty: std::collections::HashSet<u32> = std::collections::HashSet::new();
            let mut xdg_to_wl: HashMap<u32, u32> = HashMap::new();
            let mut popup_to_xdg: HashMap<u32, u32> = HashMap::new();
            let mut popup_sizes: HashMap<u32, (u32, u32)> = HashMap::new();

            while !stop_ref.load(Ordering::Relaxed) {
                let mut hdr = [0u8; 8];
                match peer.read_exact(&mut hdr) {
                    Ok(()) => {}
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => break,
                }
                let sender = u32::from_ne_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
                let size_op = u32::from_ne_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
                let size = (size_op >> 16) as usize;
                let opcode = (size_op & 0xffff) as u16;
                let mut body = vec![0u8; size.saturating_sub(8)];
                if !body.is_empty() && peer.read_exact(&mut body).is_err() {
                    break;
                }
                let iface = objects_ref
                    .lock()
                    .expect("objects lock")
                    .get(&sender)
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_owned());
                log_ref.lock().expect("log lock").push(WireMessage {
                    sender,
                    iface: iface.clone(),
                    opcode,
                    body: body.clone(),
                });

                let mut w = writer_ref.lock().expect("writer lock");
                match (iface.as_str(), opcode) {
                    ("wl_display", 0) => {
                        let cb = wire_words(&body)[0];
                        wire_send_event(&mut w, cb, 0, &0u32.to_ne_bytes());
                        wire_send_event(&mut w, 1, 1, &cb.to_ne_bytes());
                    }
                    ("wl_display", 1) => {
                        let reg = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(reg, "wl_registry".to_owned());
                        let mut globals = vec![
                            (1u32, "wl_compositor", 4u32),
                            (2, "wl_shm", 1),
                            (3, "zwlr_layer_shell_v1", layer_shell_version),
                            (4, "xdg_wm_base", 6),
                            (5, "wp_viewporter", 1),
                        ];
                        if advertise_fractional_scale {
                            globals.push((6, "wp_fractional_scale_manager_v1", 1));
                        }
                        globals.extend([
                            (7, "zxdg_output_manager_v1", 3),
                            (8, "hyprland_focus_grab_manager_v1", 1),
                            (9, "ext_background_effect_manager_v1", 1),
                            (10, "ext_session_lock_manager_v1", 1),
                            (11, "wp_cursor_shape_manager_v1", 1),
                            (12, "wl_seat", 8),
                            (13, "wl_output", 4),
                        ]);
                        if second_output {
                            globals.push((14, "wl_output", 4));
                        }
                        if advertise_text_input {
                            globals.push((15, "zwp_text_input_manager_v3", 1));
                        }
                        for (gname, giface, gver) in globals {
                            let mut args = gname.to_ne_bytes().to_vec();
                            wire_push_str(&mut args, giface);
                            args.extend_from_slice(&gver.to_ne_bytes());
                            wire_send_event(&mut w, reg, 0, &args);
                        }
                    }
                    ("wl_registry", 0) => {
                        let gname = wire_words(&body)[0];
                        let (giface, off) = wire_read_str(&body, 4);
                        let tail = wire_words(&body[off..]);
                        let new_id = tail[1];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(new_id, giface.clone());
                        if giface == "ext_background_effect_manager_v1" {
                            wire_send_event(&mut w, new_id, 0, &1u32.to_ne_bytes());
                        } else if giface == "wl_output" {
                            let (out_name, out_desc, out_scale, out_x) = if gname == 14 {
                                ("DP-2", "Second Display (DP-2)", 2i32, 1920i32)
                            } else {
                                ("DP-1", "Dell U2723QE (DP-1)", 1i32, 0i32)
                            };
                            let mut geom = Vec::new();
                            geom.extend_from_slice(&out_x.to_ne_bytes());
                            geom.extend_from_slice(&0i32.to_ne_bytes());
                            geom.extend_from_slice(&600i32.to_ne_bytes());
                            geom.extend_from_slice(&340i32.to_ne_bytes());
                            geom.extend_from_slice(&0i32.to_ne_bytes());
                            wire_push_str(&mut geom, "Dell Inc.");
                            wire_push_str(&mut geom, "DELL U2723QE");
                            geom.extend_from_slice(&0i32.to_ne_bytes());
                            wire_send_event(&mut w, new_id, 0, &geom);

                            let mut mode = Vec::new();
                            mode.extend_from_slice(&1u32.to_ne_bytes());
                            mode.extend_from_slice(&1920i32.to_ne_bytes());
                            mode.extend_from_slice(&1080i32.to_ne_bytes());
                            mode.extend_from_slice(&60000i32.to_ne_bytes());
                            wire_send_event(&mut w, new_id, 1, &mode);
                            wire_send_event(&mut w, new_id, 3, &out_scale.to_ne_bytes());
                            let mut nm = Vec::new();
                            wire_push_str(&mut nm, out_name);
                            wire_send_event(&mut w, new_id, 4, &nm);
                            let mut desc = Vec::new();
                            wire_push_str(&mut desc, out_desc);
                            wire_send_event(&mut w, new_id, 5, &desc);
                            wire_send_event(&mut w, new_id, 2, &[]);
                        } else if giface == "wl_seat" {
                            wire_send_event(&mut w, new_id, 0, &7u32.to_ne_bytes());
                        }
                    }
                    ("wl_compositor", 0) => {
                        let sid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(sid, "wl_surface".to_owned());
                    }
                    ("wl_compositor", 1) => {
                        let rid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(rid, "wl_region".to_owned());
                    }
                    ("wl_surface", 3) => {
                        let cbid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(cbid, "wl_callback".to_owned());
                    }
                    ("wl_surface", 6) => {
                        if let Some(&lid) = layer_surfaces.get(&sender) {
                            if layer_dirty.remove(&lid) {
                                let (w_px, h_px) =
                                    layer_sizes.get(&lid).copied().unwrap_or((1920, 36));
                                next_serial += 1;
                                let mut cfg = Vec::new();
                                cfg.extend_from_slice(&next_serial.to_ne_bytes());
                                cfg.extend_from_slice(
                                    &(if w_px == 0 { 1920 } else { w_px }).to_ne_bytes(),
                                );
                                cfg.extend_from_slice(
                                    &(if h_px == 0 { 36 } else { h_px }).to_ne_bytes(),
                                );
                                wire_send_event(&mut w, lid, 0, &cfg);
                            }
                        }
                    }
                    ("zwlr_layer_shell_v1", 0) => {
                        let words = wire_words(&body);
                        let lid = words[0];
                        let wl_id = words[1];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(lid, "zwlr_layer_surface_v1".to_owned());
                        layer_surfaces.insert(wl_id, lid);
                        layer_sizes.insert(lid, (1920, 36));
                        layer_dirty.insert(lid);
                    }
                    ("zwlr_layer_surface_v1", 0) => {
                        let words = wire_words(&body);
                        layer_sizes.insert(sender, (words[0], words[1]));
                        layer_dirty.insert(sender);
                    }
                    ("xdg_wm_base", 1) => {
                        let pid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(pid, "xdg_positioner".to_owned());
                    }
                    ("xdg_wm_base", 2) => {
                        let words = wire_words(&body);
                        let xid = words[0];
                        let wl_id = words[1];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(xid, "xdg_surface".to_owned());
                        xdg_to_wl.insert(xid, wl_id);
                    }
                    ("xdg_surface", 2) => {
                        let words = wire_words(&body);
                        let pid = words[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(pid, "xdg_popup".to_owned());
                        popup_to_xdg.insert(pid, sender);
                        popup_sizes.insert(pid, (180, 120));
                        next_serial += 1;
                        let mut pcfg = Vec::new();
                        pcfg.extend_from_slice(&10i32.to_ne_bytes());
                        pcfg.extend_from_slice(&40i32.to_ne_bytes());
                        pcfg.extend_from_slice(&180i32.to_ne_bytes());
                        pcfg.extend_from_slice(&120i32.to_ne_bytes());
                        wire_send_event(&mut w, pid, 0, &pcfg);
                        wire_send_event(&mut w, sender, 0, &next_serial.to_ne_bytes());
                    }
                    ("xdg_popup", 2) => {
                        let words = wire_words(&body);
                        let token = words[1];
                        wire_send_event(&mut w, sender, 2, &token.to_ne_bytes());
                        let (pw, ph) = popup_sizes.get(&sender).copied().unwrap_or((180, 120));
                        let mut pcfg = Vec::new();
                        pcfg.extend_from_slice(&20i32.to_ne_bytes());
                        pcfg.extend_from_slice(&50i32.to_ne_bytes());
                        pcfg.extend_from_slice(&(pw as i32).to_ne_bytes());
                        pcfg.extend_from_slice(&(ph as i32).to_ne_bytes());
                        wire_send_event(&mut w, sender, 0, &pcfg);
                        if let Some(&xid) = popup_to_xdg.get(&sender) {
                            next_serial += 1;
                            wire_send_event(&mut w, xid, 0, &next_serial.to_ne_bytes());
                        }
                    }
                    ("xdg_positioner", 1) => {
                        let words = wire_words(&body);
                        let _ = words;
                    }
                    ("hyprland_focus_grab_manager_v1", 0) => {
                        let gid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(gid, "hyprland_focus_grab_v1".to_owned());
                    }
                    ("ext_background_effect_manager_v1", 1) => {
                        let eid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(eid, "ext_background_effect_surface_v1".to_owned());
                    }
                    ("ext_session_lock_manager_v1", 1) => {
                        let lid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(lid, "ext_session_lock_v1".to_owned());
                        wire_send_event(&mut w, lid, 0, &[]);
                    }
                    ("ext_session_lock_v1", 1) => {
                        let lsid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(lsid, "ext_session_lock_surface_v1".to_owned());
                        next_serial += 1;
                        let mut cfg = Vec::new();
                        cfg.extend_from_slice(&next_serial.to_ne_bytes());
                        cfg.extend_from_slice(&1920u32.to_ne_bytes());
                        cfg.extend_from_slice(&1080u32.to_ne_bytes());
                        wire_send_event(&mut w, lsid, 0, &cfg);
                    }
                    ("wp_viewporter", 1) => {
                        let vid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(vid, "wp_viewport".to_owned());
                    }
                    ("wp_fractional_scale_manager_v1", 1) => {
                        let fid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(fid, "wp_fractional_scale_v1".to_owned());
                    }
                    ("wp_cursor_shape_manager_v1", 1) => {
                        let cid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(cid, "wp_cursor_shape_device_v1".to_owned());
                    }
                    ("zwp_text_input_manager_v3", 1) => {
                        let ti_id = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(ti_id, "zwp_text_input_v3".to_owned());
                    }
                    ("wl_seat", 0) => {
                        let pid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(pid, "wl_pointer".to_owned());
                    }
                    ("wl_seat", 1) => {
                        let kid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(kid, "wl_keyboard".to_owned());
                    }
                    ("zwp_idle_inhibit_manager_v1", 1) => {
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(wire_words(&body)[0], "zwp_idle_inhibitor_v1".into());
                    }
                    ("wl_seat", 2) => {
                        let tid = wire_words(&body)[0];
                        objects_ref
                            .lock()
                            .expect("objects")
                            .insert(tid, "wl_touch".to_owned());
                    }
                    _ => {}
                }
            }
        });

        let mut presenter = WaylandPresenter::from_socket(client).expect("presenter from socket");
        let server = Self {
            peer_writer,
            objects,
            log,
            stop,
            handle: Some(handle),
        };
        server.sync(&mut presenter);
        server.sync(&mut presenter);
        (presenter, server)
    }

    fn sync(&self, presenter: &mut WaylandPresenter) {
        let _ = presenter.flush();
        thread::sleep(Duration::from_millis(25));
        let _ = presenter.read_and_dispatch();
        thread::sleep(Duration::from_millis(25));
    }

    fn take_log(&self) -> Vec<WireMessage> {
        std::mem::take(&mut *self.log.lock().expect("log lock"))
    }

    fn find_object(&self, iface: &str) -> Option<u32> {
        self.objects
            .lock()
            .expect("objects lock")
            .iter()
            .find_map(|(&id, name)| (name == iface).then_some(id))
    }

    fn find_objects(&self, iface: &str) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .objects
            .lock()
            .expect("objects lock")
            .iter()
            .filter_map(|(&id, name)| (name == iface).then_some(id))
            .collect();
        ids.sort_unstable();
        ids
    }

    fn send_event(&self, object: u32, opcode: u16, args: &[u8]) {
        let mut w = self.peer_writer.lock().expect("writer lock");
        wire_send_event(&mut w, object, opcode, args);
    }

    fn send_event_with_fd(&self, object: u32, opcode: u16, args: &[u8], fd: RawFd) {
        let w = self.peer_writer.lock().expect("writer lock");
        wire_send_event_with_fd(&w, object, opcode, args, fd);
    }

    fn disconnect(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(w) = self.peer_writer.lock() {
            let _ = w.shutdown(std::net::Shutdown::Both);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn non_empty_scene(w: u32, h: u32) -> kaze_render::Scene {
    let mut list = DrawList::default();
    list.push(DrawCommand::FillRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: w as f32,
            height: h as f32,
        },
        color: RgbaColor::rgba(0.1, 0.2, 0.3, 1.0),
        radius: 0.0,
    });
    ui_draw_list_to_scene(&list, w, h)
}

#[test]
fn output_info_populates_make_model_description_and_physical_mm() {
    let (presenter, _server) = MockServer::start();
    let outputs = presenter.outputs();
    assert_eq!(outputs.len(), 1);
    let out = &outputs[0];
    assert_eq!(out.name, "DP-1");
    assert_eq!(out.make, "Dell Inc.");
    assert_eq!(out.model, "DELL U2723QE");
    assert_eq!(out.description, "Dell U2723QE (DP-1)");
    assert_eq!(out.physical_width_mm, 600);
    assert_eq!(out.physical_height_mm, 340);
}

#[test]
fn focus_grab_preserves_primary_order_two_commits_and_tracks_object_id() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");

    let mut panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 400,
        height: 500,
        exclusive_zone: 0,
        margins: (40, 12, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(400, 500))
        .expect("panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_focus_grab(&["kaze-panel", "kaze-bar"]);
    server.sync(&mut presenter);
    let msgs = server.take_log();
    let grab_msgs: Vec<_> = msgs
        .iter()
        .filter(|m| m.iface == "hyprland_focus_grab_v1")
        .collect();
    assert_eq!(grab_msgs.len(), 4);
    assert_eq!(grab_msgs[0].opcode, 0);
    assert_eq!(grab_msgs[1].opcode, 2);
    assert_eq!(grab_msgs[2].opcode, 0);
    assert_eq!(grab_msgs[3].opcode, 2);
    let first_surf = wire_words(&grab_msgs[0].body)[0];
    let second_surf = wire_words(&grab_msgs[2].body)[0];
    assert_ne!(first_surf, second_surf);

    presenter.set_focus_grab(&["kaze-panel", "kaze-bar"]);
    server.sync(&mut presenter);
    assert!(!server
        .take_log()
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_manager_v1"));

    presenter.remove_surface("kaze-panel");
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(400, 500))
        .expect("recreated panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_focus_grab(&["kaze-panel", "kaze-bar"]);
    server.sync(&mut presenter);
    let recreate_msgs = server.take_log();
    assert!(recreate_msgs
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_manager_v1" && m.opcode == 0));

    panel_spec.keyboard_mode = KeyboardMode::OnDemand;
    presenter.set_layer_keyboard_mode("kaze-panel", KeyboardMode::OnDemand);
    presenter.recommit_focus_grab();
    server.sync(&mut presenter);
    let relax_msgs = server.take_log();
    assert!(relax_msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 4));
    assert!(relax_msgs
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_manager_v1" && m.opcode == 0));
}

#[test]
fn caffeine_inhibitors_follow_anchor_lifetime_and_manager_hotplug() {
    let (mut presenter, server) = MockServer::start();
    let registry = server.find_object("wl_registry").expect("registry");
    let scene = non_empty_scene(1920, 36);
    presenter.set_idle_inhibited(true);
    presenter.upsert_surface(spec(), &scene).expect("bar");
    server.sync(&mut presenter);
    assert!(server.find_object("zwp_idle_inhibitor_v1").is_none());
    let mut args = 42u32.to_ne_bytes().to_vec();
    wire_push_str(&mut args, "zwp_idle_inhibit_manager_v1");
    args.extend_from_slice(&1u32.to_ne_bytes());
    server.send_event(registry, 0, &args);
    server.sync(&mut presenter);
    presenter.set_idle_inhibited(true);
    let wallpaper = SurfaceSpec {
        id: "wall".into(),
        namespace: "kaze-wallpaper".into(),
        ..spec()
    };
    presenter
        .upsert_surface(wallpaper, &scene)
        .expect("wallpaper");
    presenter
        .upsert_surface(
            SurfaceSpec {
                id: "panel".into(),
                namespace: "kaze-panel".into(),
                ..spec()
            },
            &scene,
        )
        .expect("panel");
    server.sync(&mut presenter);
    let count = |iface: &str, opcode| {
        server
            .take_log()
            .into_iter()
            .filter(|m| m.iface == iface && m.opcode == opcode)
            .count()
    };
    assert_eq!(count("zwp_idle_inhibit_manager_v1", 1), 2);
    presenter.remove_surface("wall");
    server.sync(&mut presenter);
    assert_eq!(count("zwp_idle_inhibitor_v1", 0), 1);
    presenter.set_idle_inhibited(false);
    server.sync(&mut presenter);
    assert_eq!(count("zwp_idle_inhibitor_v1", 0), 1);
    presenter.set_idle_inhibited(true);
    server.send_event(registry, 1, &42u32.to_ne_bytes());
    server.sync(&mut presenter);
    server.sync(&mut presenter);
    assert_eq!(count("zwp_idle_inhibitor_v1", 0), 1);
}

#[test]
fn inplace_layer_updates_avoid_surface_recreation_and_roundtrip() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec.clone(), &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let _ = server.take_log();

    bar_spec.height = 2;
    bar_spec.role = LayerRole::Overlay;
    bar_spec.anchor = Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT;
    bar_spec.margins = (4, 4, 4, 4);
    bar_spec.exclusive_zone = 0;
    bar_spec.keyboard_mode = KeyboardMode::OnDemand;
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 2))
        .expect("inplace update");
    server.sync(&mut presenter);

    let msgs = server.take_log();
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "wl_compositor" && m.opcode == 0));
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 7));
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "wl_display" && m.opcode == 0));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 0));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 1));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 8));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 3));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 2));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 4));
}

#[test]
fn per_surface_frame_callbacks_and_damage_buffer_are_isolated() {
    assert_eq!(
        compute_buffer_damage_rect((10, 20, 30, 40), (100, 100), (150, 150)),
        Some((15, 30, 45, 60))
    );
    assert_eq!(
        compute_buffer_damage_rect((0, 0, 0, 10), (100, 100), (100, 100)),
        None
    );

    let (mut presenter, server) = MockServer::start();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 200,
        height: 200,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    let toast_spec = SurfaceSpec {
        id: "kaze-toast".to_owned(),
        namespace: "kaze-toast".to_owned(),
        role: LayerRole::OverlayPassthrough,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 120,
        height: 60,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(200, 200))
        .expect("panel");
    presenter
        .upsert_surface(toast_spec, &non_empty_scene(120, 60))
        .expect("toast");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.request_frame_for("kaze-panel");
    presenter.request_frame_for("kaze-toast");
    server.sync(&mut presenter);
    let frame_msgs = server.take_log();
    let cb_ids: Vec<u32> = frame_msgs
        .iter()
        .filter(|m| m.iface == "wl_surface" && m.opcode == 3)
        .map(|m| wire_words(&m.body)[0])
        .collect();
    assert_eq!(cb_ids.len(), 2);

    presenter.remove_surface("kaze-toast");
    assert!(presenter.has_pending_frame_for("kaze-panel"));
    assert!(presenter.has_pending_frames());

    server.send_event(cb_ids[0], 0, &0u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert!(!presenter.has_pending_frame_for("kaze-panel"));
    assert_eq!(presenter.drain_ready_frames(), vec!["kaze-panel"]);

    let _ = server.take_log();
    presenter
        .render_surface_damaged(
            panel_spec,
            None,
            &non_empty_scene(200, 200),
            Some((12, 24, 48, 36)),
        )
        .expect("damaged render");
    server.sync(&mut presenter);
    let dmg_msgs: Vec<_> = server
        .take_log()
        .into_iter()
        .filter(|m| m.iface == "wl_surface" && m.opcode == 9)
        .collect();
    assert_eq!(dmg_msgs.len(), 1);
    assert_eq!(wire_words(&dmg_msgs[0].body), vec![12, 24, 48, 36]);
}

#[test]
fn xdg_popup_handles_ipc_nongrab_pointer_grab_child_and_reposition() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let _ = server.take_log();

    let ipc_popup = PopupSpec {
        id: "tray-ipc".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: false,
        anchor_rect: (100, 0, 24, 36),
        size: (180, 120),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 4),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(ipc_popup, &non_empty_scene(180, 120))
        .expect("ipc popup");
    server.sync(&mut presenter);
    let ipc_msgs = server.take_log();
    assert!(ipc_msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 5));
    assert!(!ipc_msgs
        .iter()
        .any(|m| m.iface == "xdg_popup" && m.opcode == 1));
    assert_eq!(
        presenter.popup_configured_position("tray-ipc"),
        Some((10, 40))
    );

    let mut grabbed_popup = PopupSpec {
        id: "tray-grabbed".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: false,
        anchor_rect: (200, 0, 24, 36),
        size: (180, 120),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 4),
        grab: true,
        serial: Some(42),
        reactive: true,
    };
    presenter
        .upsert_popup(grabbed_popup.clone(), &non_empty_scene(180, 120))
        .expect("grabbed popup");
    server.sync(&mut presenter);
    let grab_msgs = server.take_log();
    assert!(grab_msgs
        .iter()
        .any(|m| m.iface == "xdg_popup" && m.opcode == 1 && wire_words(&m.body)[1] == 42));

    let child_popup = PopupSpec {
        id: "tray-submenu-0".to_owned(),
        parent_id: "tray-grabbed".to_owned(),
        is_parent_popup: true,
        anchor_rect: (170, 20, 10, 24),
        size: (160, 90),
        anchor: 4,
        gravity: 4,
        constraint_adjustment: 15,
        offset: (0, 0),
        grab: true,
        serial: Some(42),
        reactive: true,
    };
    presenter
        .upsert_popup(child_popup, &non_empty_scene(160, 90))
        .expect("child popup");
    server.sync(&mut presenter);
    let child_msgs = server.take_log();
    assert!(child_msgs
        .iter()
        .any(|m| m.iface == "xdg_surface" && m.opcode == 2 && wire_words(&m.body)[1] != 0));

    grabbed_popup.offset = (8, 8);
    presenter
        .reposition_popup(&grabbed_popup)
        .expect("reposition");
    server.sync(&mut presenter);
    assert!(server
        .take_log()
        .iter()
        .any(|m| m.iface == "xdg_popup" && m.opcode == 2));

    let popup_obj = server.find_object("xdg_popup").expect("popup object");
    server.send_event(popup_obj, 1, &[]);
    server.sync(&mut presenter);
    assert!(!presenter.drain_dismissed_popups().is_empty());
}

#[test]
fn blur_rect_tessellates_rounded_corners_and_sends_null_when_off_surface() {
    let rects = tessellate_blur_rects(14, 14, 100, 80, 10.0);
    assert!(rects.len() > 3);
    assert!(rects
        .iter()
        .all(|&(rx, ry, rw, rh)| rx >= 14 && ry >= 14 && rw > 0 && rh > 0));

    let (mut presenter, server) = MockServer::start();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 588,
        height: 530,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(588, 530))
        .expect("panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_surface_blur_rect("kaze-panel", Some((14, 14, 560, 500, 12.0)));
    server.sync(&mut presenter);
    let blur_msgs = server.take_log();
    assert!(
        blur_msgs
            .iter()
            .filter(|m| m.iface == "wl_region" && m.opcode == 1)
            .count()
            > 3
    );
    assert!(blur_msgs
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1"
            && m.opcode == 1
            && wire_words(&m.body)[0] != 0));

    presenter.set_surface_blur_rect("kaze-panel", Some((2000, 2000, 100, 100, 0.0)));
    server.sync(&mut presenter);
    let off_msgs = server.take_log();
    assert!(off_msgs
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1"
            && m.opcode == 1
            && wire_words(&m.body)[0] == 0));
}

#[test]
fn touch_origin_survives_mixed_pointer_events_and_legacy_drain() {
    use kaze_shell_wayland::presenter::InputMeta;
    let (mut presenter, server) = MockServer::start();
    presenter
        .upsert_surface(spec(), &non_empty_scene(1920, 36))
        .expect("surface");
    server.sync(&mut presenter);
    let pointer = server.find_object("wl_pointer").expect("pointer");
    let touch = server.find_object("wl_touch").expect("touch");
    let surface = server.find_object("wl_surface").expect("surface");
    let words = |items: &[u32]| {
        items
            .iter()
            .copied()
            .flat_map(u32::to_ne_bytes)
            .collect::<Vec<_>>()
    };
    server.send_event(pointer, 0, &words(&[1, surface, 32 << 8, 10 << 8]));
    server.sync(&mut presenter);
    let _ = presenter.drain_input_events();
    let down = |serial| {
        server.send_event(
            touch,
            0,
            &words(&[serial, 10, surface, 3, 64 << 8, 10 << 8]),
        )
    };
    down(2);
    server.send_event(pointer, 2, &words(&[11, 60 << 8, 11 << 8]));
    server.send_event(pointer, 3, &words(&[3, 12, 0x110, 1]));
    server.send_event(touch, 2, &words(&[13, 3, 85 << 8, 15 << 8]));
    server.send_event(touch, 4, &[]);
    server.send_event(touch, 4, &[]);
    server.send_event(pointer, 3, &words(&[4, 14, 0x110, 0]));
    server.sync(&mut presenter);
    let batch = presenter.drain_input_events_with_origin();
    assert!(
        matches!(
            batch.as_slice(),
            [
                (_, InputEvent::Move(_), Some(InputMeta::Touch)),
                (_, InputEvent::Press { .. }, Some(InputMeta::Touch)),
                (_, InputEvent::Move(_), None),
                (_, InputEvent::Press { .. }, None),
                (_, InputEvent::Move(_), Some(InputMeta::Touch)),
                (_, InputEvent::TouchCancel, Some(InputMeta::Touch)),
                (_, InputEvent::Release { .. }, None),
            ]
        ),
        "{batch:?}"
    );
    down(5);
    server.send_event(touch, 1, &words(&[6, 15, 3]));
    server.sync(&mut presenter);
    let events = presenter.drain_input_events_with_origin();
    assert_eq!(events.len(), 4);
    assert!(events.iter().all(|(_, _, m)| *m == Some(InputMeta::Touch)));
    assert!(matches!(events[2].1, InputEvent::Release { .. }));
    down(7);
    server.send_event(touch, 4, &[]);
    server.sync(&mut presenter);
    let legacy = presenter.drain_input_events_with_meta();
    assert!(matches!(
        legacy.as_slice(),
        [
            (_, InputEvent::Move(_), None),
            (_, InputEvent::Press { .. }, None),
            (_, InputEvent::TouchCancel, None),
        ]
    ));
}

#[test]
fn pointer_scroll_tracks_axis_source_and_axis_stop() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);

    let pointer_id = server.find_object("wl_pointer").expect("wl_pointer");
    let surf_id = server.find_object("wl_surface").expect("wl_surface");

    let mut enter = Vec::new();
    enter.extend_from_slice(&10u32.to_ne_bytes());
    enter.extend_from_slice(&surf_id.to_ne_bytes());
    enter.extend_from_slice(&(100i32 * 256).to_ne_bytes());
    enter.extend_from_slice(&(18i32 * 256).to_ne_bytes());
    server.send_event(pointer_id, 0, &enter);
    server.send_event(pointer_id, 6, &1u32.to_ne_bytes());
    let mut axis = Vec::new();
    axis.extend_from_slice(&100u32.to_ne_bytes());
    axis.extend_from_slice(&0u32.to_ne_bytes());
    axis.extend_from_slice(&(15i32 * 256).to_ne_bytes());
    server.send_event(pointer_id, 4, &axis);
    let mut stop = Vec::new();
    stop.extend_from_slice(&101u32.to_ne_bytes());
    stop.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(pointer_id, 7, &stop);
    server.send_event(pointer_id, 5, &[]);
    server.sync(&mut presenter);

    let events = presenter.drain_input_events_with_meta();
    let scroll_meta = events
        .into_iter()
        .find_map(|(_, ev, meta)| matches!(ev, InputEvent::Scroll { .. }).then_some(meta))
        .flatten();
    assert_eq!(
        scroll_meta,
        Some(ScrollMeta {
            source: ScrollSource::Finger,
            stop: (false, true),
        })
    );
}

#[test]
fn lock_surface_uses_viewport_fractional_scale_and_clears_prefixed_focus() {
    let (mut presenter, server) = MockServer::start();
    assert!(presenter.supports_session_lock());
    let _ = server.take_log();

    let locked = presenter
        .lock_session(&[("DP-1".to_owned(), non_empty_scene(1920, 1080))])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.iface == "wp_viewporter" && m.opcode == 1));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "wp_fractional_scale_manager_v1" && m.opcode == 1));
    assert!(msgs
        .iter()
        .any(|m| m.iface == "wp_viewport" && m.opcode == 2));

    let fs_id = server
        .find_object("wp_fractional_scale_v1")
        .expect("fractional scale");
    server.send_event(fs_id, 0, &180u32.to_ne_bytes());
    server.sync(&mut presenter);
    let fs_msgs = server.take_log();
    assert!(fs_msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8 && wire_words(&m.body)[0] == 1));

    let pointer_id = server.find_object("wl_pointer").expect("wl_pointer");
    let surf_id = server.find_object("wl_surface").expect("wl_surface");
    let mut enter = Vec::new();
    enter.extend_from_slice(&20u32.to_ne_bytes());
    enter.extend_from_slice(&surf_id.to_ne_bytes());
    enter.extend_from_slice(&0i32.to_ne_bytes());
    enter.extend_from_slice(&0i32.to_ne_bytes());
    server.send_event(pointer_id, 0, &enter);
    server.sync(&mut presenter);
    assert_eq!(
        presenter.pointer_focus_surface(),
        Some("kaze-lockscreen:DP-1")
    );

    presenter.unlock_session().expect("unlock");
    assert_eq!(presenter.pointer_focus_surface(), None);
}

#[test]
fn cursor_shape_includes_capture_and_resize_variants() {
    let shapes = [
        CursorShape::Crosshair,
        CursorShape::Move,
        CursorShape::NwseResize,
        CursorShape::NeswResize,
        CursorShape::EwResize,
        CursorShape::NsResize,
    ];
    assert_eq!(shapes.len(), 6);
}

#[test]
fn focus_grab_clears_when_empty_and_recreates_when_secondary_surface_recreated() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec.clone(), &non_empty_scene(1920, 36))
        .expect("bar");
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 400,
        height: 500,
        exclusive_zone: 0,
        margins: (40, 12, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(400, 500))
        .expect("panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_focus_grab(&["kaze-panel", "kaze-bar"]);
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.remove_surface("kaze-bar");
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("recreated bar");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_focus_grab(&["kaze-panel", "kaze-bar"]);
    server.sync(&mut presenter);
    let secondary_recreate = server.take_log();
    assert!(secondary_recreate
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_manager_v1" && m.opcode == 0));
    let grab_adds: Vec<_> = secondary_recreate
        .iter()
        .filter(|m| m.iface == "hyprland_focus_grab_v1" && (m.opcode == 0 || m.opcode == 2))
        .collect();
    assert_eq!(grab_adds.len(), 4);

    presenter.set_focus_grab(&[]);
    server.sync(&mut presenter);
    let clear_msgs = server.take_log();
    assert!(clear_msgs
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_v1" && m.opcode == 3));

    presenter.set_focus_grab(&["nonexistent"]);
    server.sync(&mut presenter);
    assert!(!server
        .take_log()
        .iter()
        .any(|m| m.iface == "hyprland_focus_grab_manager_v1"));
}

#[test]
fn xdg_popup_zero_serial_skips_grab_and_layer_parent_rejects_popup_flag() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let _ = server.take_log();

    let zero_serial_popup = PopupSpec {
        id: "tray-zero".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: false,
        anchor_rect: (120, 0, 24, 36),
        size: (180, 120),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 4),
        grab: true,
        serial: Some(0),
        reactive: true,
    };
    presenter
        .upsert_popup(zero_serial_popup, &non_empty_scene(180, 120))
        .expect("zero serial popup");
    server.sync(&mut presenter);
    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 5));
    assert!(!msgs.iter().any(|m| m.iface == "xdg_popup" && m.opcode == 1));

    let bad_parent_popup = PopupSpec {
        id: "tray-bad-parent".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: true,
        anchor_rect: (10, 10, 10, 10),
        size: (120, 80),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 0),
        grab: false,
        serial: None,
        reactive: true,
    };
    assert!(presenter
        .upsert_popup(bad_parent_popup, &non_empty_scene(120, 80))
        .is_err());
}

#[test]
fn blur_rect_handles_zero_negative_oversized_radius_and_surface_resize() {
    assert!(tessellate_blur_rects(0, 0, 0, 100, 12.0).is_empty());
    assert!(tessellate_blur_rects(0, 0, 100, -5, 12.0).is_empty());
    let odd_clamped = tessellate_blur_rects(10, 10, 40, 11, 50.0);
    assert!(!odd_clamped.is_empty());
    assert!(odd_clamped.iter().all(|&(rx, ry, rw, rh)| rx >= 10
        && ry >= 10
        && rx + rw <= 50
        && ry + rh <= 21
        && rw > 0
        && rh > 0));

    let (mut presenter, server) = MockServer::start();
    let mut panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 400,
        height: 300,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(400, 300))
        .expect("panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_surface_blur_rect("kaze-panel", Some((0, 0, 0, 100, 12.0)));
    server.sync(&mut presenter);
    let zero_msgs = server.take_log();
    assert!(!zero_msgs
        .iter()
        .any(|m| m.iface == "ext_background_effect_manager_v1"
            || m.iface == "ext_background_effect_surface_v1"));

    presenter.set_surface_blur_rect("kaze-panel", Some((14, 14, 372, 272, 12.0)));
    server.sync(&mut presenter);
    assert!(server
        .take_log()
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1"
            && m.opcode == 1
            && wire_words(&m.body)[0] != 0));

    presenter.set_surface_blur_rect("kaze-panel", Some((0, 0, 0, 100, 12.0)));
    server.sync(&mut presenter);
    assert!(server
        .take_log()
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1"
            && m.opcode == 1
            && wire_words(&m.body)[0] == 0));

    presenter.set_surface_blur_rect("kaze-panel", Some((14, 14, 372, 272, 12.0)));
    server.sync(&mut presenter);
    let _ = server.take_log();

    panel_spec.width = 500;
    panel_spec.height = 400;
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(500, 400))
        .expect("resized panel");
    server.sync(&mut presenter);
    assert!(server
        .take_log()
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1"
            && m.opcode == 1
            && wire_words(&m.body)[0] != 0));

    presenter.set_surface_blur_rect("kaze-panel", Some((14, 14, 372, 272, f32::NAN)));
    server.sync(&mut presenter);
    assert!(server
        .take_log()
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1" && m.opcode == 1));
    presenter.set_surface_blur_rect("kaze-panel", Some((14, 14, 372, 272, f32::NAN)));
    server.sync(&mut presenter);
    assert!(!server
        .take_log()
        .iter()
        .any(|m| m.iface == "ext_background_effect_surface_v1" && m.opcode == 1));
}

#[test]
fn output_scale_fallback_without_fractional_scale_updates_layer_and_lock_surfaces() {
    let (mut presenter, server) = MockServer::start_with_options(false, true);
    let output_ids = server.find_objects("wl_output");
    assert_eq!(output_ids.len(), 2);

    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 200,
        height: 150,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface_on_output(panel_spec, Some("DP-1"), &non_empty_scene(200, 150))
        .expect("panel on DP-1");
    server.sync(&mut presenter);
    let initial_msgs = server.take_log();
    assert!(!initial_msgs
        .iter()
        .any(|m| m.iface == "wp_fractional_scale_manager_v1"));
    assert!(initial_msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8 && wire_words(&m.body)[0] == 1));

    let outputs = presenter.outputs();
    assert!(outputs.iter().any(|o| o.name == "DP-1" && o.scale == 1));
    assert!(outputs.iter().any(|o| o.name == "DP-2" && o.scale == 2));
    let scale2_oid = output_ids[1];
    let panel_wl = server.find_object("wl_surface").expect("panel wl_surface");

    server.send_event(panel_wl, 0, &scale2_oid.to_ne_bytes());
    server.sync(&mut presenter);
    let enter_msgs = server.take_log();
    assert!(enter_msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8 && wire_words(&m.body)[0] == 2));

    server.send_event(panel_wl, 1, &scale2_oid.to_ne_bytes());
    server.sync(&mut presenter);
    let leave_msgs = server.take_log();
    assert!(leave_msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8 && wire_words(&m.body)[0] == 1));

    presenter.remove_surface("kaze-panel");
    server.sync(&mut presenter);
    let _ = server.take_log();

    let locked = presenter
        .lock_session(&[
            ("DP-1".to_owned(), non_empty_scene(1920, 1080)),
            ("DP-2".to_owned(), non_empty_scene(1920, 1080)),
        ])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    let _ = server.take_log();

    for oid in &output_ids {
        server.send_event(*oid, 3, &2i32.to_ne_bytes());
    }
    server.sync(&mut presenter);
    let lock_scale_msgs = server.take_log();
    assert!(lock_scale_msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8 && wire_words(&m.body)[0] == 2));
}

#[test]
fn compose_preedit_and_pointer_touch_reset_compose_state() {
    let _guard = ENV_LOCK.lock();
    if let Ok(_guard) = _guard {
        let prior_lc = env::var_os("LC_ALL");
        env::set_var("LC_ALL", "en_US.UTF-8");

        let (mut presenter, server) = MockServer::start();
        let panel_spec = SurfaceSpec {
            id: "kaze-panel".to_owned(),
            namespace: "kaze-panel".to_owned(),
            role: LayerRole::Overlay,
            anchor: Anchor::TOP | Anchor::RIGHT,
            width: 320,
            height: 240,
            exclusive_zone: 0,
            margins: (0, 0, 0, 0),
            keyboard_mode: KeyboardMode::Exclusive,
            input_rect: None,
        };
        presenter
            .upsert_surface(panel_spec, &non_empty_scene(320, 240))
            .expect("panel");
        server.sync(&mut presenter);

        let kbd_id = server.find_object("wl_keyboard").expect("wl_keyboard");
        let pointer_id = server.find_object("wl_pointer").expect("wl_pointer");
        let touch_id = server.find_object("wl_touch").expect("wl_touch");
        let surf_id = server.find_object("wl_surface").expect("wl_surface");

        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &ctx,
            "evdev",
            "pc105",
            "us",
            "intl",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("intl keymap");
        let mut km_bytes = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        km_bytes.push(0);

        let fd_name = std::ffi::CString::new("kaze-test-keymap").expect("cstr");
        let fd = unsafe { libc::memfd_create(fd_name.as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0);
        let mut written = 0usize;
        while written < km_bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    km_bytes[written..].as_ptr().cast(),
                    km_bytes.len() - written,
                )
            };
            assert!(n > 0);
            written += n as usize;
        }
        let _ = unsafe { libc::lseek(fd, 0, libc::SEEK_SET) };

        let mut km_args = Vec::new();
        km_args.extend_from_slice(&1u32.to_ne_bytes());
        km_args.extend_from_slice(&(km_bytes.len() as u32).to_ne_bytes());
        server.send_event_with_fd(kbd_id, 0, &km_args, fd);
        unsafe {
            libc::close(fd);
        }

        let mut kb_enter = Vec::new();
        kb_enter.extend_from_slice(&50u32.to_ne_bytes());
        kb_enter.extend_from_slice(&surf_id.to_ne_bytes());
        kb_enter.extend_from_slice(&0u32.to_ne_bytes());
        server.send_event(kbd_id, 1, &kb_enter);
        server.sync(&mut presenter);
        let _ = presenter.drain_input_events();

        let send_key = |serial: u32, keycode: u32, state: u32| {
            let mut ev = Vec::new();
            ev.extend_from_slice(&serial.to_ne_bytes());
            ev.extend_from_slice(&100u32.to_ne_bytes());
            ev.extend_from_slice(&keycode.to_ne_bytes());
            ev.extend_from_slice(&state.to_ne_bytes());
            server.send_event(kbd_id, 3, &ev);
        };

        send_key(51, 40, 1);
        server.sync(&mut presenter);
        let ev1 = presenter.drain_input_events();
        assert!(ev1.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Preedit(p)) if !p.is_empty())
        }));

        let mut btn = Vec::new();
        btn.extend_from_slice(&52u32.to_ne_bytes());
        btn.extend_from_slice(&101u32.to_ne_bytes());
        btn.extend_from_slice(&0x110u32.to_ne_bytes());
        btn.extend_from_slice(&1u32.to_ne_bytes());
        server.send_event(pointer_id, 3, &btn);
        server.sync(&mut presenter);
        let ev2 = presenter.drain_input_events();
        assert!(ev2.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Preedit(p)) if p.is_empty())
        }));

        send_key(53, 30, 1);
        server.sync(&mut presenter);
        let ev3 = presenter.drain_input_events();
        assert!(ev3.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Commit(c)) if c == "a")
        }));

        send_key(54, 40, 1);
        server.sync(&mut presenter);
        let _ = presenter.drain_input_events();

        let mut tdown = Vec::new();
        tdown.extend_from_slice(&55u32.to_ne_bytes());
        tdown.extend_from_slice(&102u32.to_ne_bytes());
        tdown.extend_from_slice(&surf_id.to_ne_bytes());
        tdown.extend_from_slice(&0i32.to_ne_bytes());
        tdown.extend_from_slice(&(10i32 * 256).to_ne_bytes());
        tdown.extend_from_slice(&(10i32 * 256).to_ne_bytes());
        server.send_event(touch_id, 0, &tdown);
        server.sync(&mut presenter);
        let ev4 = presenter.drain_input_events();
        assert!(ev4.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Preedit(p)) if p.is_empty())
        }));

        send_key(56, 30, 1);
        server.sync(&mut presenter);
        let ev5 = presenter.drain_input_events();
        assert!(ev5.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Commit(c)) if c == "a")
        }));

        if let Some(value) = prior_lc {
            env::set_var("LC_ALL", value);
        } else {
            env::remove_var("LC_ALL");
        }
    }
}

#[test]
fn removing_parent_popup_or_layer_destroys_child_popups_deepest_first() {
    let (mut presenter, server) = MockServer::start();
    let mut bar_spec = spec();
    bar_spec.id = "kaze-bar".to_owned();
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let _ = server.take_log();

    let parent_popup = PopupSpec {
        id: "menu-parent".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: false,
        anchor_rect: (100, 0, 24, 36),
        size: (180, 120),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 4),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(parent_popup, &non_empty_scene(180, 120))
        .expect("parent popup");
    server.sync(&mut presenter);
    let parent_msgs = server.take_log();
    let parent_popup_obj = parent_msgs
        .iter()
        .find(|m| m.iface == "xdg_surface" && m.opcode == 2)
        .map(|m| wire_words(&m.body)[0])
        .expect("parent xdg_popup id");

    let child_popup = PopupSpec {
        id: "menu-child".to_owned(),
        parent_id: "menu-parent".to_owned(),
        is_parent_popup: true,
        anchor_rect: (170, 10, 10, 24),
        size: (160, 90),
        anchor: 4,
        gravity: 4,
        constraint_adjustment: 15,
        offset: (0, 0),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(child_popup, &non_empty_scene(160, 90))
        .expect("child popup");
    server.sync(&mut presenter);
    let child_msgs = server.take_log();
    let child_popup_obj = child_msgs
        .iter()
        .find(|m| m.iface == "xdg_surface" && m.opcode == 2)
        .map(|m| wire_words(&m.body)[0])
        .expect("child xdg_popup id");

    presenter.remove_popup("menu-parent");
    server.sync(&mut presenter);
    let destroy_msgs = server.take_log();
    let child_destroy_pos = destroy_msgs
        .iter()
        .position(|m| m.sender == child_popup_obj && m.iface == "xdg_popup" && m.opcode == 0)
        .expect("child popup destroyed");
    let parent_destroy_pos = destroy_msgs
        .iter()
        .position(|m| m.sender == parent_popup_obj && m.iface == "xdg_popup" && m.opcode == 0)
        .expect("parent popup destroyed");
    assert!(child_destroy_pos < parent_destroy_pos);

    let root_popup = PopupSpec {
        id: "bar-popup".to_owned(),
        parent_id: "kaze-bar".to_owned(),
        is_parent_popup: false,
        anchor_rect: (100, 0, 24, 36),
        size: (180, 120),
        anchor: 2,
        gravity: 2,
        constraint_adjustment: 15,
        offset: (0, 4),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(root_popup, &non_empty_scene(180, 120))
        .expect("root popup");
    server.sync(&mut presenter);
    let root_msgs = server.take_log();
    let root_popup_obj = root_msgs
        .iter()
        .find(|m| m.iface == "xdg_surface" && m.opcode == 2)
        .map(|m| wire_words(&m.body)[0])
        .expect("root xdg_popup id");

    presenter.remove_surface("kaze-bar");
    server.sync(&mut presenter);
    let layer_destroy_msgs = server.take_log();
    let popup_destroy_pos = layer_destroy_msgs
        .iter()
        .position(|m| m.sender == root_popup_obj && m.iface == "xdg_popup" && m.opcode == 0)
        .expect("popup destroyed on layer removal");
    let layer_destroy_pos = layer_destroy_msgs
        .iter()
        .position(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 7)
        .expect("layer destroyed");
    assert!(popup_destroy_pos < layer_destroy_pos);
}

#[test]
fn output_hot_unplug_only_clears_focus_for_removed_lock_surface() {
    let (mut presenter, server) = MockServer::start_with_options(true, true);
    let locked = presenter
        .lock_session(&[
            ("DP-1".to_owned(), non_empty_scene(1920, 1080)),
            ("DP-2".to_owned(), non_empty_scene(1920, 1080)),
        ])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);

    let lock_msgs = server.take_log();
    let output_ids = server.find_objects("wl_output");
    assert_eq!(output_ids.len(), 2);
    let dp1_output_id = output_ids[0];
    let dp1_surface_id = lock_msgs
        .iter()
        .find(|m| {
            m.iface == "ext_session_lock_v1"
                && m.opcode == 1
                && wire_words(&m.body)[2] == dp1_output_id
        })
        .map(|m| wire_words(&m.body)[1])
        .expect("dp1 lock wl_surface");

    let pointer_id = server.find_object("wl_pointer").expect("wl_pointer");
    let mut enter = Vec::new();
    enter.extend_from_slice(&30u32.to_ne_bytes());
    enter.extend_from_slice(&dp1_surface_id.to_ne_bytes());
    enter.extend_from_slice(&0i32.to_ne_bytes());
    enter.extend_from_slice(&0i32.to_ne_bytes());
    server.send_event(pointer_id, 0, &enter);
    server.sync(&mut presenter);
    assert_eq!(
        presenter.pointer_focus_surface(),
        Some("kaze-lockscreen:DP-1")
    );

    let registry_id = server.find_object("wl_registry").expect("wl_registry");
    server.send_event(registry_id, 1, &14u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert_eq!(
        presenter.pointer_focus_surface(),
        Some("kaze-lockscreen:DP-1")
    );

    server.send_event(registry_id, 1, &13u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert_eq!(presenter.pointer_focus_surface(), None);
}

#[test]
fn modifier_shortcut_skips_compose_and_clears_preedit_in_presenter() {
    let _guard = ENV_LOCK.lock();
    if let Ok(_guard) = _guard {
        let prior_lc = env::var_os("LC_ALL");
        env::set_var("LC_ALL", "en_US.UTF-8");

        let (mut presenter, server) = MockServer::start();
        let panel_spec = SurfaceSpec {
            id: "kaze-panel".to_owned(),
            namespace: "kaze-panel".to_owned(),
            role: LayerRole::Overlay,
            anchor: Anchor::TOP | Anchor::RIGHT,
            width: 320,
            height: 240,
            exclusive_zone: 0,
            margins: (0, 0, 0, 0),
            keyboard_mode: KeyboardMode::Exclusive,
            input_rect: None,
        };
        presenter
            .upsert_surface(panel_spec, &non_empty_scene(320, 240))
            .expect("panel");
        server.sync(&mut presenter);

        let kbd_id = server.find_object("wl_keyboard").expect("wl_keyboard");
        let surf_id = server.find_object("wl_surface").expect("wl_surface");

        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &ctx,
            "evdev",
            "pc105",
            "us",
            "intl",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("intl keymap");
        let ctrl_idx = keymap.mod_get_index(xkb::MOD_NAME_CTRL);
        let mut km_bytes = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        km_bytes.push(0);

        let fd_name = std::ffi::CString::new("kaze-test-keymap-mod").expect("cstr");
        let fd = unsafe { libc::memfd_create(fd_name.as_ptr(), libc::MFD_CLOEXEC) };
        assert!(fd >= 0);
        let mut written = 0usize;
        while written < km_bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    km_bytes[written..].as_ptr().cast(),
                    km_bytes.len() - written,
                )
            };
            assert!(n > 0);
            written += n as usize;
        }
        let _ = unsafe { libc::lseek(fd, 0, libc::SEEK_SET) };

        let mut km_args = Vec::new();
        km_args.extend_from_slice(&1u32.to_ne_bytes());
        km_args.extend_from_slice(&(km_bytes.len() as u32).to_ne_bytes());
        server.send_event_with_fd(kbd_id, 0, &km_args, fd);
        unsafe {
            libc::close(fd);
        }

        let mut kb_enter = Vec::new();
        kb_enter.extend_from_slice(&50u32.to_ne_bytes());
        kb_enter.extend_from_slice(&surf_id.to_ne_bytes());
        kb_enter.extend_from_slice(&0u32.to_ne_bytes());
        server.send_event(kbd_id, 1, &kb_enter);
        server.sync(&mut presenter);
        let _ = presenter.drain_input_events();

        let send_key = |serial: u32, keycode: u32, state: u32| {
            let mut ev = Vec::new();
            ev.extend_from_slice(&serial.to_ne_bytes());
            ev.extend_from_slice(&100u32.to_ne_bytes());
            ev.extend_from_slice(&keycode.to_ne_bytes());
            ev.extend_from_slice(&state.to_ne_bytes());
            server.send_event(kbd_id, 3, &ev);
        };
        let send_mods = |serial: u32, depressed: u32| {
            let mut ev = Vec::new();
            ev.extend_from_slice(&serial.to_ne_bytes());
            ev.extend_from_slice(&depressed.to_ne_bytes());
            ev.extend_from_slice(&0u32.to_ne_bytes());
            ev.extend_from_slice(&0u32.to_ne_bytes());
            ev.extend_from_slice(&0u32.to_ne_bytes());
            server.send_event(kbd_id, 4, &ev);
        };

        send_key(51, 40, 1);
        server.sync(&mut presenter);
        let ev1 = presenter.drain_input_events();
        assert!(ev1.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Preedit(p)) if !p.is_empty())
        }));

        send_mods(52, 1 << ctrl_idx);
        send_key(53, 46, 1);
        server.sync(&mut presenter);
        let ev2 = presenter.drain_input_events();
        assert!(ev2.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Preedit(p)) if p.is_empty())
        }));
        assert!(ev2.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::KeyPress { key, modifiers } if key == "c" && modifiers.control)
        }));
        assert!(!ev2
            .iter()
            .any(|(_, ev)| { matches!(ev, InputEvent::TextInput(TextEvent::Commit(_))) }));

        send_mods(54, 0);
        send_key(55, 30, 1);
        server.sync(&mut presenter);
        let ev3 = presenter.drain_input_events();
        assert!(ev3.iter().any(|(id, ev)| {
            id == "kaze-panel"
                && matches!(ev, InputEvent::TextInput(TextEvent::Commit(c)) if c == "a")
        }));

        if let Some(value) = prior_lc {
            env::set_var("LC_ALL", value);
        } else {
            env::remove_var("LC_ALL");
        }
    }
}

#[test]
fn dropping_confirmed_lock_presenter_fails_closed_with_destroy_only() {
    let (mut presenter, server) = MockServer::start();
    let locked = presenter
        .lock_session(&[("DP-1".to_owned(), non_empty_scene(1920, 1080))])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    assert!(presenter.is_session_locked());
    let _ = server.take_log();

    drop(presenter);
    thread::sleep(Duration::from_millis(50));

    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.iface == "ext_session_lock_v1" && m.opcode == 0));
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "ext_session_lock_v1" && m.opcode == 2));
}

#[test]
fn session_lock_finished_after_confirmed_sends_destroy_not_unlock() {
    let (mut presenter, server) = MockServer::start();
    let locked = presenter
        .lock_session(&[("DP-1".to_owned(), non_empty_scene(1920, 1080))])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    assert!(presenter.is_session_locked());
    let lock_id = server
        .find_object("ext_session_lock_v1")
        .expect("ext_session_lock_v1");
    let _ = server.take_log();

    server.send_event(lock_id, 1, &[]);
    server.sync(&mut presenter);
    assert!(presenter.take_lock_finished());
    assert!(!presenter.has_lock_state());

    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.iface == "ext_session_lock_v1" && m.opcode == 0));
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "ext_session_lock_v1" && m.opcode == 2));
}

#[test]
fn explicit_unlock_session_after_confirmed_sends_unlock_and_destroy() {
    let (mut presenter, server) = MockServer::start();
    let locked = presenter
        .lock_session(&[("DP-1".to_owned(), non_empty_scene(1920, 1080))])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    assert!(presenter.is_session_locked());
    let _ = server.take_log();

    presenter.unlock_session().expect("unlock");
    server.sync(&mut presenter);
    assert!(!presenter.has_lock_state());

    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.iface == "ext_session_lock_v1" && m.opcode == 2));
}

#[test]
fn read_and_dispatch_returns_err_when_compositor_disconnects() {
    let (mut presenter, mut server) = MockServer::start();
    assert!(presenter.read_and_dispatch().is_ok());

    server.disconnect();

    let mut failed = false;
    for _ in 0..4 {
        if presenter.read_and_dispatch().is_err() {
            failed = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(failed);
}

#[test]
fn global_remove_releases_wl_output_proxy_v3_plus() {
    let (mut presenter, server) = MockServer::start_with_options(true, true);
    let outputs = server.find_objects("wl_output");
    assert_eq!(outputs.len(), 2);
    let dp2_output_id = outputs[1];
    let registry_id = server.find_object("wl_registry").expect("wl_registry");
    let _ = server.take_log();

    server.send_event(registry_id, 1, &14u32.to_ne_bytes());
    server.sync(&mut presenter);

    let msgs = server.take_log();
    assert!(msgs
        .iter()
        .any(|m| m.sender == dp2_output_id && m.iface == "wl_output" && m.opcode == 0));
}

#[test]
fn lock_surface_integer_scale_event_queues_and_flushes_redraw() {
    let (mut presenter, server) = MockServer::start_with_options(false, false);
    let locked = presenter
        .lock_session(&[("DP-1".to_owned(), non_empty_scene(1920, 1080))])
        .expect("lock session");
    assert!(locked);
    server.sync(&mut presenter);
    let lock_msgs = server.take_log();
    let lock_wl_surface = lock_msgs
        .iter()
        .find(|m| m.iface == "ext_session_lock_v1" && m.opcode == 1)
        .map(|m| wire_words(&m.body)[1])
        .expect("lock wl_surface");
    let output_id = server.find_object("wl_output").expect("wl_output");

    server.send_event(output_id, 3, &2i32.to_ne_bytes());
    server.sync(&mut presenter);

    let msgs = server.take_log();
    assert!(msgs.iter().any(|m| {
        m.sender == lock_wl_surface
            && m.iface == "wl_surface"
            && m.opcode == 8
            && wire_words(&m.body).first().copied() == Some(2)
    }));
    assert!(msgs
        .iter()
        .any(|m| m.sender == lock_wl_surface && m.iface == "wl_surface" && m.opcode == 1));
    assert!(msgs
        .iter()
        .any(|m| m.sender == lock_wl_surface && m.iface == "wl_surface" && m.opcode == 6));
}

#[test]
fn keymap_zero_size_truncated_fd_and_overflow_keycode_do_not_crash() {
    let (mut presenter, server) = MockServer::start();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 320,
        height: 240,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(320, 240))
        .expect("panel");
    server.sync(&mut presenter);

    let kbd_id = server.find_object("wl_keyboard").expect("wl_keyboard");
    let surf_id = server.find_object("wl_surface").expect("wl_surface");

    let name = std::ffi::CString::new("kaze-test-empty-km").expect("cstr");
    let empty_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    assert!(empty_fd >= 0);
    let mut zero_args = Vec::new();
    zero_args.extend_from_slice(&1u32.to_ne_bytes());
    zero_args.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event_with_fd(kbd_id, 0, &zero_args, empty_fd);
    unsafe {
        libc::close(empty_fd);
    }

    let short_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    assert!(short_fd >= 0);
    let short_payload = b"short";
    let written =
        unsafe { libc::write(short_fd, short_payload.as_ptr().cast(), short_payload.len()) };
    assert_eq!(written as usize, short_payload.len());
    let mut short_args = Vec::new();
    short_args.extend_from_slice(&1u32.to_ne_bytes());
    short_args.extend_from_slice(&4096u32.to_ne_bytes());
    server.send_event_with_fd(kbd_id, 0, &short_args, short_fd);
    unsafe {
        libc::close(short_fd);
    }
    server.sync(&mut presenter);

    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &ctx,
        "evdev",
        "pc105",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .expect("us keymap");
    let mut km_bytes = keymap
        .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
        .into_bytes();
    km_bytes.push(0);
    let valid_fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    assert!(valid_fd >= 0);
    let mut off = 0usize;
    while off < km_bytes.len() {
        let n = unsafe {
            libc::write(
                valid_fd,
                km_bytes[off..].as_ptr().cast(),
                km_bytes.len() - off,
            )
        };
        assert!(n > 0);
        off += n as usize;
    }
    let _ = unsafe { libc::lseek(valid_fd, 0, libc::SEEK_SET) };
    let mut valid_args = Vec::new();
    valid_args.extend_from_slice(&1u32.to_ne_bytes());
    valid_args.extend_from_slice(&(km_bytes.len() as u32).to_ne_bytes());
    server.send_event_with_fd(kbd_id, 0, &valid_args, valid_fd);
    unsafe {
        libc::close(valid_fd);
    }

    let mut enter = Vec::new();
    enter.extend_from_slice(&10u32.to_ne_bytes());
    enter.extend_from_slice(&surf_id.to_ne_bytes());
    enter.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(kbd_id, 1, &enter);

    let mut overflow_key = Vec::new();
    overflow_key.extend_from_slice(&11u32.to_ne_bytes());
    overflow_key.extend_from_slice(&1u32.to_ne_bytes());
    overflow_key.extend_from_slice(&u32::MAX.to_ne_bytes());
    overflow_key.extend_from_slice(&1u32.to_ne_bytes());
    server.send_event(kbd_id, 3, &overflow_key);
    server.sync(&mut presenter);

    let events = presenter.drain_input_events();
    assert!(events
        .iter()
        .any(|(id, ev)| id == "kaze-panel" && matches!(ev, InputEvent::KeyPress { .. })));
}

#[test]
fn teardown_surface_clears_active_touch_and_held_key_and_global_remove_clears_stale_output_id() {
    let (mut presenter, server) = MockServer::start_with_options(true, true);
    let bar_spec = SurfaceSpec {
        id: "kaze-bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 320,
        height: 240,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let bar_surf_id = server.find_object("wl_surface").expect("bar wl_surface");

    presenter
        .upsert_surface(panel_spec, &non_empty_scene(320, 240))
        .expect("panel");
    server.sync(&mut presenter);
    let panel_surf_id = server
        .find_objects("wl_surface")
        .into_iter()
        .find(|&id| id != bar_surf_id)
        .expect("panel wl_surface");

    let kbd_id = server.find_object("wl_keyboard").expect("wl_keyboard");
    let touch_id = server.find_object("wl_touch").expect("wl_touch");
    let pointer_id = server.find_object("wl_pointer").expect("wl_pointer");
    let outputs = server.find_objects("wl_output");
    assert_eq!(outputs.len(), 2);
    let dp1_output_id = outputs[0];
    let dp2_output_id = outputs[1];

    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &ctx,
        "evdev",
        "pc105",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .expect("us keymap");
    let mut km_bytes = keymap
        .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
        .into_bytes();
    km_bytes.push(0);
    let name = std::ffi::CString::new("kaze-test-teardown-km").expect("cstr");
    let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    assert!(fd >= 0);
    let mut off = 0usize;
    while off < km_bytes.len() {
        let n = unsafe { libc::write(fd, km_bytes[off..].as_ptr().cast(), km_bytes.len() - off) };
        assert!(n > 0);
        off += n as usize;
    }
    let _ = unsafe { libc::lseek(fd, 0, libc::SEEK_SET) };
    let mut km_args = Vec::new();
    km_args.extend_from_slice(&1u32.to_ne_bytes());
    km_args.extend_from_slice(&(km_bytes.len() as u32).to_ne_bytes());
    server.send_event_with_fd(kbd_id, 0, &km_args, fd);
    unsafe {
        libc::close(fd);
    }

    let mut repeat_info = Vec::new();
    repeat_info.extend_from_slice(&25i32.to_ne_bytes());
    repeat_info.extend_from_slice(&200i32.to_ne_bytes());
    server.send_event(kbd_id, 5, &repeat_info);

    let mut kbd_enter = Vec::new();
    kbd_enter.extend_from_slice(&20u32.to_ne_bytes());
    kbd_enter.extend_from_slice(&panel_surf_id.to_ne_bytes());
    kbd_enter.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(kbd_id, 1, &kbd_enter);

    let mut key_down = Vec::new();
    key_down.extend_from_slice(&21u32.to_ne_bytes());
    key_down.extend_from_slice(&1u32.to_ne_bytes());
    key_down.extend_from_slice(&30u32.to_ne_bytes());
    key_down.extend_from_slice(&1u32.to_ne_bytes());
    server.send_event(kbd_id, 3, &key_down);

    let mut touch_down = Vec::new();
    touch_down.extend_from_slice(&22u32.to_ne_bytes());
    touch_down.extend_from_slice(&2u32.to_ne_bytes());
    touch_down.extend_from_slice(&panel_surf_id.to_ne_bytes());
    touch_down.extend_from_slice(&0i32.to_ne_bytes());
    touch_down.extend_from_slice(&(10i32 << 8).to_ne_bytes());
    touch_down.extend_from_slice(&(10i32 << 8).to_ne_bytes());
    server.send_event(touch_id, 0, &touch_down);
    server.sync(&mut presenter);

    assert!(presenter.next_repeat_timeout().is_some());
    let _ = presenter.drain_input_events();

    presenter.remove_surface("kaze-panel");
    assert!(presenter.next_repeat_timeout().is_none());

    let mut touch_down_bar = Vec::new();
    touch_down_bar.extend_from_slice(&23u32.to_ne_bytes());
    touch_down_bar.extend_from_slice(&3u32.to_ne_bytes());
    touch_down_bar.extend_from_slice(&bar_surf_id.to_ne_bytes());
    touch_down_bar.extend_from_slice(&1i32.to_ne_bytes());
    touch_down_bar.extend_from_slice(&(20i32 << 8).to_ne_bytes());
    touch_down_bar.extend_from_slice(&(12i32 << 8).to_ne_bytes());
    server.send_event(touch_id, 0, &touch_down_bar);
    server.sync(&mut presenter);

    let touch_events = presenter.drain_input_events();
    assert!(touch_events
        .iter()
        .any(|(id, ev)| id == "kaze-bar" && matches!(ev, InputEvent::Press { .. })));

    server.send_event(bar_surf_id, 0, &dp1_output_id.to_ne_bytes());
    server.send_event(bar_surf_id, 0, &dp2_output_id.to_ne_bytes());
    let mut ptr_enter = Vec::new();
    ptr_enter.extend_from_slice(&24u32.to_ne_bytes());
    ptr_enter.extend_from_slice(&bar_surf_id.to_ne_bytes());
    ptr_enter.extend_from_slice(&(5i32 << 8).to_ne_bytes());
    ptr_enter.extend_from_slice(&(5i32 << 8).to_ne_bytes());
    server.send_event(pointer_id, 0, &ptr_enter);
    server.sync(&mut presenter);
    assert_eq!(presenter.focused_output_name().as_deref(), Some("DP-2"));

    let registry_id = server.find_object("wl_registry").expect("wl_registry");
    server.send_event(registry_id, 1, &14u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert_eq!(presenter.focused_output_name().as_deref(), Some("DP-1"));
}

#[test]
fn global_remove_recomputes_fallback_integer_scale_and_queues_redraw() {
    let (mut presenter, server) = MockServer::start_with_options(false, true);
    let bar_spec = SurfaceSpec {
        id: "kaze-bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let bar_surf_id = server.find_object("wl_surface").expect("bar wl_surface");
    let outputs = server.find_objects("wl_output");
    assert_eq!(outputs.len(), 2);
    let dp1_output_id = outputs[0];
    let dp2_output_id = outputs[1];

    server.send_event(bar_surf_id, 0, &dp1_output_id.to_ne_bytes());
    server.send_event(bar_surf_id, 0, &dp2_output_id.to_ne_bytes());
    server.sync(&mut presenter);

    let entered_msgs = server.take_log();
    assert!(entered_msgs.iter().any(|m| {
        m.sender == bar_surf_id
            && m.iface == "wl_surface"
            && m.opcode == 8
            && wire_words(&m.body).first().copied() == Some(2)
    }));

    let registry_id = server.find_object("wl_registry").expect("wl_registry");
    server.send_event(registry_id, 1, &14u32.to_ne_bytes());
    server.sync(&mut presenter);

    let removed_msgs = server.take_log();
    assert!(removed_msgs.iter().any(|m| {
        m.sender == bar_surf_id
            && m.iface == "wl_surface"
            && m.opcode == 8
            && wire_words(&m.body).first().copied() == Some(1)
    }));
    assert!(removed_msgs
        .iter()
        .any(|m| m.sender == bar_surf_id && m.iface == "wl_surface" && m.opcode == 6));
}

#[test]
fn stale_layer_and_popup_proxy_events_do_not_destroy_or_configure_recreated_surface() {
    let (mut presenter, server) = MockServer::start();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 320,
        height: 240,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(320, 240))
        .expect("initial panel");
    server.sync(&mut presenter);
    let old_layer = server
        .find_objects("zwlr_layer_surface_v1")
        .into_iter()
        .max()
        .expect("old layer");

    presenter.remove_surface("kaze-panel");
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(320, 240))
        .expect("recreated panel");
    server.sync(&mut presenter);
    let new_layer = server
        .find_objects("zwlr_layer_surface_v1")
        .into_iter()
        .max()
        .expect("new layer");
    assert_ne!(old_layer, new_layer);

    server.send_event(old_layer, 1, &[]);
    server.sync(&mut presenter);
    assert_eq!(
        presenter.surface_configured_size("kaze-panel"),
        Some((320, 240))
    );

    let popup_spec = PopupSpec {
        id: "kaze-tray-menu".to_owned(),
        parent_id: "kaze-panel".to_owned(),
        is_parent_popup: false,
        anchor_rect: (10, 10, 20, 20),
        size: (180, 120),
        anchor: 0,
        gravity: 0,
        constraint_adjustment: 0,
        offset: (0, 0),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(popup_spec.clone(), &non_empty_scene(180, 120))
        .expect("initial popup");
    server.sync(&mut presenter);
    let old_popup = server
        .find_objects("xdg_popup")
        .into_iter()
        .max()
        .expect("old popup");

    presenter.remove_popup("kaze-tray-menu");
    presenter
        .upsert_popup(popup_spec.clone(), &non_empty_scene(180, 120))
        .expect("recreated popup");
    server.sync(&mut presenter);
    let new_popup = server
        .find_objects("xdg_popup")
        .into_iter()
        .max()
        .expect("new popup");
    assert_ne!(old_popup, new_popup);

    server.send_event(old_popup, 1, &[]);
    server.sync(&mut presenter);
    assert!(presenter.drain_dismissed_popups().is_empty());
    assert_eq!(
        presenter.surface_configured_size("kaze-tray-menu"),
        Some((180, 120))
    );

    let mut wrong_parent = popup_spec;
    wrong_parent.parent_id = "other-parent".to_owned();
    assert!(presenter.reposition_popup(&wrong_parent).is_err());
}

#[test]
fn layer_shell_v3_maps_ondemand_to_exclusive_and_second_seat_ignored() {
    let (mut presenter, server) = MockServer::start_with_config(true, false, 3, false);
    let _ = server.take_log();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 240,
        height: 180,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(240, 180))
        .expect("v3 panel");
    server.sync(&mut presenter);
    let msgs = server.take_log();
    let kb_modes: Vec<u32> = msgs
        .iter()
        .filter(|m| m.iface == "zwlr_layer_surface_v1" && m.opcode == 4)
        .filter_map(|m| wire_words(&m.body).first().copied())
        .collect();
    assert_eq!(kb_modes, vec![1]);

    let registry_id = server.find_object("wl_registry").expect("wl_registry");
    let mut extra_seat = 99u32.to_ne_bytes().to_vec();
    wire_push_str(&mut extra_seat, "wl_seat");
    extra_seat.extend_from_slice(&8u32.to_ne_bytes());
    server.send_event(registry_id, 0, &extra_seat);
    server.sync(&mut presenter);
    let extra_seat_msgs = server.take_log();
    assert!(!extra_seat_msgs
        .iter()
        .any(|m| m.iface == "wl_registry" && m.opcode == 0 && wire_words(&m.body)[0] == 99));

    server.send_event(registry_id, 1, &12u32.to_ne_bytes());
    server.sync(&mut presenter);
    let seat_remove_msgs = server.take_log();
    assert!(seat_remove_msgs
        .iter()
        .any(|m| m.iface == "wl_seat" && m.opcode == 3));
}

#[test]
fn ime_done_orders_preedit_clear_before_delete_and_teardown_clears_pending_and_stale_leave_ignored()
{
    let (mut presenter, server) = MockServer::start_with_config(true, false, 4, true);
    let s1_spec = SurfaceSpec {
        id: "s1".to_owned(),
        namespace: "s1".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::LEFT,
        width: 200,
        height: 100,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    let mut s2_spec = s1_spec.clone();
    s2_spec.id = "s2".to_owned();
    s2_spec.namespace = "s2".to_owned();
    presenter
        .upsert_surface(s1_spec, &non_empty_scene(200, 100))
        .expect("s1");
    server.sync(&mut presenter);
    let s1_wl = server
        .find_objects("wl_surface")
        .into_iter()
        .max()
        .expect("s1 wl_surface");
    presenter
        .upsert_surface(s2_spec, &non_empty_scene(200, 100))
        .expect("s2");
    server.sync(&mut presenter);
    let s2_wl = server
        .find_objects("wl_surface")
        .into_iter()
        .max()
        .expect("s2 wl_surface");
    assert_ne!(s1_wl, s2_wl);

    let ti = server
        .find_object("zwp_text_input_v3")
        .expect("zwp_text_input_v3");
    let pointer = server.find_object("wl_pointer").expect("wl_pointer");
    let keyboard = server.find_object("wl_keyboard").expect("wl_keyboard");

    server.send_event(ti, 0, &s1_wl.to_ne_bytes());
    let mut preedit_args = Vec::new();
    wire_push_str(&mut preedit_args, "abc");
    preedit_args.extend_from_slice(&0i32.to_ne_bytes());
    preedit_args.extend_from_slice(&3i32.to_ne_bytes());
    server.send_event(ti, 2, &preedit_args);
    server.send_event(ti, 5, &1u32.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = presenter.drain_input_events();

    let mut del_args = Vec::new();
    del_args.extend_from_slice(&1u32.to_ne_bytes());
    del_args.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(ti, 4, &del_args);
    let mut commit_args = Vec::new();
    wire_push_str(&mut commit_args, "x");
    server.send_event(ti, 3, &commit_args);
    server.send_event(ti, 5, &2u32.to_ne_bytes());
    server.sync(&mut presenter);

    let ime_events: Vec<kaze_ui::input::TextEvent> = presenter
        .drain_input_events()
        .into_iter()
        .filter_map(|(sid, ev)| match ev {
            kaze_ui::input::InputEvent::TextInput(te) if sid == "s1" => Some(te),
            _ => None,
        })
        .collect();
    assert_eq!(
        ime_events,
        vec![
            kaze_ui::input::TextEvent::Preedit(String::new()),
            kaze_ui::input::TextEvent::DeleteSurrounding {
                before_bytes: 1,
                after_bytes: 0,
            },
            kaze_ui::input::TextEvent::Commit("x".to_owned()),
        ]
    );

    let mut secret_commit = Vec::new();
    wire_push_str(&mut secret_commit, "secret");
    server.send_event(ti, 3, &secret_commit);
    server.sync(&mut presenter);
    presenter.remove_surface("s1");

    let mut kbd_enter = Vec::new();
    kbd_enter.extend_from_slice(&10u32.to_ne_bytes());
    kbd_enter.extend_from_slice(&s2_wl.to_ne_bytes());
    kbd_enter.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(keyboard, 1, &kbd_enter);
    let mut ptr_enter = Vec::new();
    ptr_enter.extend_from_slice(&11u32.to_ne_bytes());
    ptr_enter.extend_from_slice(&s2_wl.to_ne_bytes());
    ptr_enter.extend_from_slice(&0i32.to_ne_bytes());
    ptr_enter.extend_from_slice(&0i32.to_ne_bytes());
    server.send_event(pointer, 0, &ptr_enter);
    server.send_event(ti, 5, &3u32.to_ne_bytes());
    let mut stale_leave = Vec::new();
    stale_leave.extend_from_slice(&12u32.to_ne_bytes());
    stale_leave.extend_from_slice(&s1_wl.to_ne_bytes());
    server.send_event(pointer, 1, &stale_leave);
    server.send_event(keyboard, 2, &stale_leave);
    server.sync(&mut presenter);

    assert_eq!(presenter.pointer_focus_surface(), Some("s2"));
    assert_eq!(presenter.keyboard_focus_surface(), Some("s2"));
    let leaked = presenter.drain_input_events();
    assert!(!leaked.iter().any(|(_, ev)| matches!(
        ev,
        kaze_ui::input::InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(s)) if s == "secret"
    )));
}

#[test]
fn trimmed_wallpaper_scale_change_defers_buffer_scale_and_zero_fractional_scale_ignored() {
    let (mut presenter, server) = MockServer::start_with_options(false, true);
    let wp_spec = SurfaceSpec {
        id: "kaze-wallpaper".to_owned(),
        namespace: "kaze-wallpaper".to_owned(),
        role: LayerRole::Background,
        anchor: Anchor::TOP | Anchor::LEFT,
        width: 1920,
        height: 1080,
        exclusive_zone: -1,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    presenter
        .upsert_surface_on_output(wp_spec, Some("DP-1"), &non_empty_scene(1920, 1080))
        .expect("wallpaper");
    server.sync(&mut presenter);
    presenter.trim_idle_caches();
    let _ = server.take_log();

    let dp1 = server.find_objects("wl_output")[0];
    server.send_event(dp1, 3, &2i32.to_ne_bytes());
    server.sync(&mut presenter);
    assert!(presenter.take_wallpaper_redraw_needed());
    let msgs = server.take_log();
    assert!(!msgs
        .iter()
        .any(|m| m.iface == "wl_surface" && m.opcode == 8));

    let (mut frac_presenter, frac_server) = MockServer::start_with_options(true, false);
    let bar_spec = SurfaceSpec {
        id: "kaze-bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    frac_presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    frac_server.sync(&mut frac_presenter);
    let fs_obj = frac_server
        .find_object("wp_fractional_scale_v1")
        .expect("wp_fractional_scale_v1");
    frac_server.send_event(fs_obj, 0, &0u32.to_ne_bytes());
    frac_server.sync(&mut frac_presenter);
    assert!(frac_presenter.primary_scale() >= 1.0);
}

#[test]
fn seat_global_remove_and_rebind_emits_leave_clears_preedit_and_ignores_stale_proxies() {
    let (mut presenter, server) = MockServer::start_with_config(true, false, 4, true);
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::LEFT,
        width: 240,
        height: 160,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec, &non_empty_scene(240, 160))
        .expect("panel");
    server.sync(&mut presenter);

    let wl_surf = server.find_object("wl_surface").expect("wl_surface");
    let old_seat = server.find_object("wl_seat").expect("old wl_seat");
    let old_ptr = server.find_object("wl_pointer").expect("old wl_pointer");
    let old_kbd = server.find_object("wl_keyboard").expect("old wl_keyboard");
    let old_touch = server.find_object("wl_touch").expect("old wl_touch");
    let old_ti = server
        .find_object("zwp_text_input_v3")
        .expect("old zwp_text_input_v3");
    let registry_id = server.find_object("wl_registry").expect("wl_registry");

    let mut ptr_enter = Vec::new();
    ptr_enter.extend_from_slice(&10u32.to_ne_bytes());
    ptr_enter.extend_from_slice(&wl_surf.to_ne_bytes());
    ptr_enter.extend_from_slice(&(12i32 << 8).to_ne_bytes());
    ptr_enter.extend_from_slice(&(14i32 << 8).to_ne_bytes());
    server.send_event(old_ptr, 0, &ptr_enter);

    server.send_event(old_ti, 0, &wl_surf.to_ne_bytes());
    let mut preedit_args = Vec::new();
    wire_push_str(&mut preedit_args, "nip");
    preedit_args.extend_from_slice(&0i32.to_ne_bytes());
    preedit_args.extend_from_slice(&3i32.to_ne_bytes());
    server.send_event(old_ti, 2, &preedit_args);
    server.send_event(old_ti, 5, &1u32.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = presenter.drain_input_events();
    assert_eq!(presenter.pointer_focus_surface(), Some("kaze-panel"));

    server.send_event(registry_id, 1, &12u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert_eq!(presenter.pointer_focus_surface(), None);
    let remove_events = presenter.drain_input_events();
    assert!(remove_events
        .iter()
        .any(|(id, ev)| id == "kaze-panel" && matches!(ev, InputEvent::Leave)));
    assert!(remove_events.iter().any(|(id, ev)| {
        id == "kaze-panel"
            && matches!(
                ev,
                InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit(s)) if s.is_empty()
            )
    }));

    let mut new_seat_global = 22u32.to_ne_bytes().to_vec();
    wire_push_str(&mut new_seat_global, "wl_seat");
    new_seat_global.extend_from_slice(&8u32.to_ne_bytes());
    server.send_event(registry_id, 0, &new_seat_global);
    server.sync(&mut presenter);
    server.sync(&mut presenter);

    let new_seat = server
        .find_objects("wl_seat")
        .into_iter()
        .max()
        .expect("new wl_seat");
    let new_ptr = server
        .find_objects("wl_pointer")
        .into_iter()
        .max()
        .expect("new wl_pointer");
    let new_kbd = server
        .find_objects("wl_keyboard")
        .into_iter()
        .max()
        .expect("new wl_keyboard");
    let new_touch = server
        .find_objects("wl_touch")
        .into_iter()
        .max()
        .expect("new wl_touch");
    let new_ti = server
        .find_objects("zwp_text_input_v3")
        .into_iter()
        .max()
        .expect("new zwp_text_input_v3");
    assert_ne!(old_seat, new_seat);
    assert_ne!(old_ptr, new_ptr);
    assert_ne!(old_kbd, new_kbd);
    assert_ne!(old_touch, new_touch);
    assert_ne!(old_ti, new_ti);
    assert!(server.find_objects("wp_cursor_shape_device_v1").len() >= 2);

    let mut new_ptr_enter = Vec::new();
    new_ptr_enter.extend_from_slice(&50u32.to_ne_bytes());
    new_ptr_enter.extend_from_slice(&wl_surf.to_ne_bytes());
    new_ptr_enter.extend_from_slice(&(5i32 << 8).to_ne_bytes());
    new_ptr_enter.extend_from_slice(&(5i32 << 8).to_ne_bytes());
    server.send_event(new_ptr, 0, &new_ptr_enter);
    server.sync(&mut presenter);
    assert_eq!(presenter.pointer_focus_surface(), Some("kaze-panel"));
    let _ = presenter.drain_input_events();

    server.send_event(old_seat, 0, &0u32.to_ne_bytes());
    let mut old_leave = Vec::new();
    old_leave.extend_from_slice(&51u32.to_ne_bytes());
    old_leave.extend_from_slice(&wl_surf.to_ne_bytes());
    server.send_event(old_ptr, 1, &old_leave);
    let mut old_kbd_enter = Vec::new();
    old_kbd_enter.extend_from_slice(&52u32.to_ne_bytes());
    old_kbd_enter.extend_from_slice(&wl_surf.to_ne_bytes());
    old_kbd_enter.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(old_kbd, 1, &old_kbd_enter);
    let mut old_touch_down = Vec::new();
    old_touch_down.extend_from_slice(&53u32.to_ne_bytes());
    old_touch_down.extend_from_slice(&1u32.to_ne_bytes());
    old_touch_down.extend_from_slice(&wl_surf.to_ne_bytes());
    old_touch_down.extend_from_slice(&0i32.to_ne_bytes());
    old_touch_down.extend_from_slice(&0i32.to_ne_bytes());
    old_touch_down.extend_from_slice(&0i32.to_ne_bytes());
    server.send_event(old_touch, 0, &old_touch_down);
    server.send_event(old_ti, 0, &wl_surf.to_ne_bytes());
    let mut old_commit = Vec::new();
    wire_push_str(&mut old_commit, "stale");
    server.send_event(old_ti, 3, &old_commit);
    server.send_event(old_ti, 5, &2u32.to_ne_bytes());
    server.sync(&mut presenter);

    assert_eq!(presenter.pointer_focus_surface(), Some("kaze-panel"));
    assert_eq!(presenter.keyboard_focus_surface(), None);
    assert!(presenter.drain_input_events().is_empty());
}

#[test]
fn direct_enter_switches_clear_prior_hover_scroll_and_ime_without_cross_surface_leak() {
    let (mut presenter, server) = MockServer::start_with_config(true, false, 4, true);
    let s1_spec = SurfaceSpec {
        id: "s1".to_owned(),
        namespace: "s1".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::LEFT,
        width: 200,
        height: 100,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::Exclusive,
        input_rect: None,
    };
    let mut s2_spec = s1_spec.clone();
    s2_spec.id = "s2".to_owned();
    s2_spec.namespace = "s2".to_owned();
    presenter
        .upsert_surface(s1_spec, &non_empty_scene(200, 100))
        .expect("s1");
    server.sync(&mut presenter);
    let s1_wl = server
        .find_objects("wl_surface")
        .into_iter()
        .max()
        .expect("s1 wl_surface");
    presenter
        .upsert_surface(s2_spec, &non_empty_scene(200, 100))
        .expect("s2");
    server.sync(&mut presenter);
    let s2_wl = server
        .find_objects("wl_surface")
        .into_iter()
        .max()
        .expect("s2 wl_surface");

    let ptr = server.find_object("wl_pointer").expect("wl_pointer");
    let kbd = server.find_object("wl_keyboard").expect("wl_keyboard");
    let ti = server
        .find_object("zwp_text_input_v3")
        .expect("zwp_text_input_v3");

    let mut enter_s1 = Vec::new();
    enter_s1.extend_from_slice(&1u32.to_ne_bytes());
    enter_s1.extend_from_slice(&s1_wl.to_ne_bytes());
    enter_s1.extend_from_slice(&0i32.to_ne_bytes());
    enter_s1.extend_from_slice(&0i32.to_ne_bytes());
    server.send_event(ptr, 0, &enter_s1);
    let mut axis_v120 = Vec::new();
    axis_v120.extend_from_slice(&0u32.to_ne_bytes());
    axis_v120.extend_from_slice(&120i32.to_ne_bytes());
    server.send_event(ptr, 9, &axis_v120);

    let mut enter_s2 = Vec::new();
    enter_s2.extend_from_slice(&2u32.to_ne_bytes());
    enter_s2.extend_from_slice(&s2_wl.to_ne_bytes());
    enter_s2.extend_from_slice(&(10i32 << 8).to_ne_bytes());
    enter_s2.extend_from_slice(&(10i32 << 8).to_ne_bytes());
    server.send_event(ptr, 0, &enter_s2);
    server.send_event(ptr, 5, &[]);
    server.sync(&mut presenter);

    let ptr_events = presenter.drain_input_events();
    assert!(ptr_events
        .iter()
        .any(|(id, ev)| id == "s1" && matches!(ev, InputEvent::Leave)));
    assert!(!ptr_events
        .iter()
        .any(|(id, ev)| id == "s2" && matches!(ev, InputEvent::Scroll { .. })));

    server.send_event(ti, 0, &s1_wl.to_ne_bytes());
    let mut preedit_args = Vec::new();
    wire_push_str(&mut preedit_args, "comp");
    preedit_args.extend_from_slice(&0i32.to_ne_bytes());
    preedit_args.extend_from_slice(&4i32.to_ne_bytes());
    server.send_event(ti, 2, &preedit_args);
    server.send_event(ti, 5, &1u32.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = presenter.drain_input_events();

    server.send_event(ti, 0, &s2_wl.to_ne_bytes());
    server.sync(&mut presenter);
    let switch_events = presenter.drain_input_events();
    assert!(switch_events.iter().any(|(id, ev)| {
        id == "s1"
            && matches!(
                ev,
                InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit(s)) if s.is_empty()
            )
    }));

    server.send_event(ti, 1, &s2_wl.to_ne_bytes());
    let mut kbd_enter_s2 = Vec::new();
    kbd_enter_s2.extend_from_slice(&3u32.to_ne_bytes());
    kbd_enter_s2.extend_from_slice(&s2_wl.to_ne_bytes());
    kbd_enter_s2.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(kbd, 1, &kbd_enter_s2);
    let mut leaked_commit = Vec::new();
    wire_push_str(&mut leaked_commit, "orphan");
    server.send_event(ti, 3, &leaked_commit);
    server.send_event(ti, 5, &2u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert!(presenter.drain_input_events().is_empty());
}

#[test]
fn server_dismissed_popup_chain_and_parent_close_record_all_popups_and_drop_destroys_focus_grab() {
    let (mut presenter, server) = MockServer::start();
    let panel_spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-panel".to_owned(),
        role: LayerRole::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        width: 320,
        height: 240,
        exclusive_zone: 0,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::OnDemand,
        input_rect: None,
    };
    presenter
        .upsert_surface(panel_spec.clone(), &non_empty_scene(320, 240))
        .expect("panel");
    server.sync(&mut presenter);

    let root_popup = PopupSpec {
        id: "kaze-tray-menu".to_owned(),
        parent_id: "kaze-panel".to_owned(),
        is_parent_popup: false,
        anchor_rect: (10, 10, 20, 20),
        size: (180, 120),
        anchor: 0,
        gravity: 0,
        constraint_adjustment: 0,
        offset: (0, 0),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(root_popup.clone(), &non_empty_scene(180, 120))
        .expect("root popup");
    server.sync(&mut presenter);
    let root_popup_id = server
        .find_objects("xdg_popup")
        .into_iter()
        .max()
        .expect("root xdg_popup");

    let child_popup = PopupSpec {
        id: "kaze-tray-submenu-0".to_owned(),
        parent_id: "kaze-tray-menu".to_owned(),
        is_parent_popup: true,
        anchor_rect: (160, 10, 10, 20),
        size: (140, 80),
        anchor: 0,
        gravity: 0,
        constraint_adjustment: 0,
        offset: (0, 0),
        grab: false,
        serial: None,
        reactive: true,
    };
    presenter
        .upsert_popup(child_popup, &non_empty_scene(140, 80))
        .expect("child popup");
    server.sync(&mut presenter);
    let child_popup_id = server
        .find_objects("xdg_popup")
        .into_iter()
        .max()
        .expect("child xdg_popup");
    assert_ne!(root_popup_id, child_popup_id);
    let _ = server.take_log();

    server.send_event(root_popup_id, 1, &[]);
    server.sync(&mut presenter);
    let dismissed = presenter.drain_dismissed_popups();
    assert!(dismissed.contains(&"kaze-tray-menu".to_owned()));
    assert!(dismissed.contains(&"kaze-tray-submenu-0".to_owned()));

    let destroy_order: Vec<u32> = server
        .take_log()
        .into_iter()
        .filter(|m| m.iface == "xdg_popup" && m.opcode == 0)
        .map(|m| m.sender)
        .collect();
    assert_eq!(destroy_order, vec![child_popup_id, root_popup_id]);

    presenter
        .upsert_popup(root_popup, &non_empty_scene(180, 120))
        .expect("recreated popup");
    server.sync(&mut presenter);
    let panel_layer = server
        .find_objects("zwlr_layer_surface_v1")
        .into_iter()
        .max()
        .expect("panel layer");
    server.send_event(panel_layer, 1, &[]);
    server.sync(&mut presenter);
    assert!(presenter
        .drain_dismissed_popups()
        .contains(&"kaze-tray-menu".to_owned()));

    presenter
        .upsert_surface(panel_spec, &non_empty_scene(320, 240))
        .expect("panel for grab");
    server.sync(&mut presenter);
    presenter.set_focus_grab(&["kaze-panel"]);
    server.sync(&mut presenter);
    let grab_id = server
        .find_object("hyprland_focus_grab_v1")
        .expect("focus grab");
    let _ = server.take_log();
    drop(presenter);
    thread::sleep(Duration::from_millis(40));
    let drop_msgs = server.take_log();
    assert!(drop_msgs
        .iter()
        .any(|m| m.sender == grab_id && m.iface == "hyprland_focus_grab_v1" && m.opcode == 3));
}

#[test]
fn integer_scale_cycle_one_two_one_commits_matching_buffer_scale_atomically() {
    let (mut presenter, server) = MockServer::start_with_options(false, false);
    let bar_spec = SurfaceSpec {
        id: "kaze-bar".to_owned(),
        namespace: "kaze-bar".to_owned(),
        role: LayerRole::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 36,
        exclusive_zone: 36,
        margins: (0, 0, 0, 0),
        keyboard_mode: KeyboardMode::None,
        input_rect: None,
    };
    presenter
        .upsert_surface(bar_spec, &non_empty_scene(1920, 36))
        .expect("bar");
    server.sync(&mut presenter);
    let bar_surf = server.find_object("wl_surface").expect("bar wl_surface");
    let dp1 = server.find_objects("wl_output")[0];
    let _ = server.take_log();

    for expected_scale in [2i32, 1i32] {
        server.send_event(dp1, 3, &expected_scale.to_ne_bytes());
        server.sync(&mut presenter);
        let msgs = server.take_log();
        let scale_pos = msgs.iter().position(|m| {
            m.sender == bar_surf
                && m.iface == "wl_surface"
                && m.opcode == 8
                && wire_words(&m.body).first().copied() == Some(expected_scale as u32)
        });
        let attach_pos = msgs
            .iter()
            .position(|m| m.sender == bar_surf && m.iface == "wl_surface" && m.opcode == 1);
        let commit_pos = msgs
            .iter()
            .position(|m| m.sender == bar_surf && m.iface == "wl_surface" && m.opcode == 6);
        assert!(scale_pos.is_some());
        assert!(attach_pos.is_some());
        assert!(commit_pos.is_some());
        assert!(scale_pos < commit_pos && attach_pos < commit_pos);
    }
}

#[test]
fn tray_exit_stays_on_the_last_presented_root_across_focus_and_popup_done() {
    let (mut presenter, server) = MockServer::start_with_options(false, true);
    let outputs = server.find_objects("wl_output");
    assert_eq!(outputs.len(), 2);
    let layer_outputs = || {
        server
            .take_log()
            .into_iter()
            .filter(|m| m.iface == "zwlr_layer_shell_v1" && m.opcode == 0)
            .map(|m| wire_words(&m.body)[2])
            .collect::<Vec<_>>()
    };
    let scene = non_empty_scene(220, 128);
    let tray = SurfaceSpec {
        id: "kaze-tray-menu".into(),
        namespace: "kaze-panel".into(),
        role: LayerRole::Overlay,
        width: 220,
        height: 128,
        ..SurfaceSpec::default()
    };
    let closing = SurfaceSpec {
        id: "kaze-tray-menu-closing".into(),
        input_rect: Some((0, 0, 0, 0)),
        ..tray.clone()
    };
    let bar = SurfaceSpec {
        id: "kaze-bar:DP-1".into(),
        ..spec()
    };
    let popup = PopupSpec {
        id: tray.id.clone(),
        parent_id: bar.id.clone(),
        anchor_rect: (100, 0, 24, 36),
        size: (220, 128),
        ..PopupSpec::default()
    };
    presenter
        .upsert_surface_on_output(bar, Some("DP-1"), &non_empty_scene(1920, 36))
        .expect("parent");
    server.sync(&mut presenter);
    assert_eq!(layer_outputs(), vec![outputs[0]]);
    presenter
        .upsert_popup(popup.clone(), &scene)
        .expect("open on DP-1");
    server.sync(&mut presenter);
    let root = server.find_object("xdg_popup").expect("root");
    server.send_event(root, 1, &[]);
    server.sync(&mut presenter);
    assert_eq!(presenter.drain_dismissed_popups(), vec![tray.id.clone()]);
    presenter
        .upsert_surface_on_output(closing.clone(), Some("DP-2"), &scene)
        .expect("exit after focus switches");
    server.sync(&mut presenter);
    assert_eq!(layer_outputs(), vec![outputs[0]]);
    for out in ["DP-1", "DP-2"] {
        presenter
            .upsert_surface_on_output(closing.clone(), Some(out), &scene)
            .expect("same exit");
        server.sync(&mut presenter);
        assert!(layer_outputs().is_empty());
    }
    presenter.remove_surface(&closing.id);
    presenter
        .upsert_surface_on_output(tray.clone(), Some("DP-2"), &scene)
        .expect("layer fallback");
    server.sync(&mut presenter);
    assert_eq!(layer_outputs(), vec![outputs[1]]);
    presenter
        .upsert_surface_on_output(tray.clone(), Some("DP-2"), &scene)
        .expect("same root");
    presenter.remove_surface(&tray.id);
    presenter
        .upsert_surface_on_output(closing.clone(), Some("DP-1"), &scene)
        .expect("exit after fallback");
    server.sync(&mut presenter);
    assert_eq!(layer_outputs(), vec![outputs[1]]);
    presenter.remove_surface(&closing.id);
    presenter.upsert_popup(popup, &scene).expect("replacement");
    presenter.remove_popup(&tray.id);
    presenter
        .upsert_surface_on_output(closing, Some("DP-2"), &scene)
        .expect("uncommitted generation");
    server.sync(&mut presenter);
    assert!(layer_outputs().is_empty());
}

#[test]
fn detached_tray_output_cannot_rehome_a_cached_exit() {
    let (mut presenter, server) = MockServer::start_with_options(false, true);
    let scene = non_empty_scene(220, 128);
    let mut tray = SurfaceSpec {
        id: "kaze-tray-menu".into(),
        namespace: "kaze-panel".into(),
        role: LayerRole::Overlay,
        width: 220,
        height: 128,
        ..SurfaceSpec::default()
    };
    presenter
        .upsert_surface_on_output(tray.clone(), Some("DP-1"), &scene)
        .expect("open");
    server.sync(&mut presenter);
    presenter.remove_surface(&tray.id);
    tray.id = "kaze-tray-menu-closing".into();
    presenter
        .upsert_surface_on_output(tray.clone(), Some("DP-1"), &scene)
        .expect("close on same output");
    server.sync(&mut presenter);
    assert_eq!(
        presenter.surface_configured_size(&tray.id),
        Some((220, 128))
    );
    let registry = server.find_object("wl_registry").expect("registry");
    server.send_event(registry, 1, &13u32.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = server.take_log();
    presenter
        .upsert_surface_on_output(tray.clone(), Some("DP-2"), &scene)
        .expect("last tick");
    server.sync(&mut presenter);
    assert_eq!(presenter.surface_configured_size(&tray.id), None);
    assert!(!server
        .take_log()
        .iter()
        .any(|m| m.iface == "zwlr_layer_shell_v1" && m.opcode == 0));
}

#[test]
fn password_text_input_stays_disabled_drops_ime_done_and_tracks_surface_mapping() {
    let (mut presenter, server) = MockServer::start_with_config(false, false, 4, true);
    let spec = SurfaceSpec {
        id: "kaze-panel".to_owned(),
        namespace: "kaze-polkit".to_owned(),
        role: LayerRole::Overlay,
        width: 480,
        height: 260,
        keyboard_mode: KeyboardMode::Exclusive,
        ..SurfaceSpec::default()
    };
    presenter
        .upsert_surface(spec, &non_empty_scene(480, 260))
        .expect("upsert polkit");
    assert!(!presenter.is_surface_mapped("kaze-panel"));
    server.sync(&mut presenter);
    assert!(presenter.is_surface_mapped("kaze-panel"));

    let wl_surf = server.find_object("wl_surface").expect("wl_surface");
    let ti = server
        .find_object("zwp_text_input_v3")
        .expect("zwp_text_input_v3");
    server.send_event(ti, 0, &wl_surf.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = server.take_log();

    presenter.set_text_input_state_with_surrounding(
        true,
        false,
        Some((12, 24, 4, 18)),
        Some(("abc", 3, 3)),
    );
    server.sync(&mut presenter);
    let enable_log = server.take_log();
    assert!(enable_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 1));
    assert!(enable_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 7));
    assert!(!enable_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 2));

    let mut preedit_args = Vec::new();
    wire_push_str(&mut preedit_args, "vi");
    preedit_args.extend_from_slice(&0i32.to_ne_bytes());
    preedit_args.extend_from_slice(&2i32.to_ne_bytes());
    server.send_event(ti, 2, &preedit_args);
    server.send_event(ti, 5, &1u32.to_ne_bytes());
    server.sync(&mut presenter);
    let _ = presenter.drain_input_events();
    let _ = server.take_log();

    presenter.set_text_input_state_with_surrounding(true, true, Some((12, 24, 4, 18)), None);
    server.sync(&mut presenter);
    let pw_events = presenter.drain_input_events();
    assert!(pw_events.iter().any(|(id, ev)| {
        id == "kaze-panel"
            && matches!(
                ev,
                InputEvent::TextInput(kaze_ui::input::TextEvent::Preedit(s)) if s.is_empty()
            )
    }));
    let pw_log = server.take_log();
    assert!(pw_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 2));
    assert!(pw_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 7));
    assert!(!pw_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 1));

    let mut del_args = Vec::new();
    del_args.extend_from_slice(&1u32.to_ne_bytes());
    del_args.extend_from_slice(&0u32.to_ne_bytes());
    server.send_event(ti, 4, &del_args);
    let mut commit_args = Vec::new();
    wire_push_str(&mut commit_args, "viet");
    server.send_event(ti, 3, &commit_args);
    server.send_event(ti, 2, &preedit_args);
    server.send_event(ti, 5, &2u32.to_ne_bytes());
    server.sync(&mut presenter);
    assert!(presenter.drain_input_events().is_empty());

    let _ = server.take_log();
    presenter.set_text_input_state_with_surrounding(
        true,
        false,
        Some((12, 24, 4, 18)),
        Some(("", 0, 0)),
    );
    server.sync(&mut presenter);
    let reenable_log = server.take_log();
    assert!(reenable_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 1));
    assert!(reenable_log
        .iter()
        .any(|m| m.iface == "zwp_text_input_v3" && m.opcode == 7));
}
