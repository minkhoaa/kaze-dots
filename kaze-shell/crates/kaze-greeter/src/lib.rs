#![deny(clippy::unwrap_used)]

mod ipc;
mod sync;

pub use sync::{export, verify, SyncSource};

use calloop::channel;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopSignal};
use calloop_wayland_source::WaylandSource;
use kaze_core::config::InputKeybindsConfig;
use kaze_core::desktop::{scan_applications_in, DesktopApp};
use kaze_core::greeter::GreeterBundle;
use kaze_core::surface::GREETER_SURFACE;
use kaze_core::{
    t, ClockTime, Color, DirtyFlags, HitTarget, I18nKey, KeyEvent, KeyboardMode, Locale, PaintCmd,
    PointerButton, Rect, SurfaceSpec, SystemEvent, TextAlign, TextInputOutcome, TextInputState,
    UserAccountState,
};
use kaze_lock::auth_view::{paint_auth, AuthView};
use kaze_ui::UiState;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc::SyncSender, Arc};
use zeroize::Zeroizing;

type Pixels = (u32, u32, Arc<[u8]>);
const POWERS: [(I18nKey, &str); 3] = [
    (I18nKey::PowerSuspend, "suspend"),
    (I18nKey::PowerReboot, "reboot"),
    (I18nKey::GreeterPowerOff, "poweroff"),
];

pub fn run(cache: &Path, sessions_dir: &Path) -> Result<(), String> {
    let socket = std::env::var_os("GREETD_SOCK")
        .map(PathBuf::from)
        .ok_or("GREETD_SOCK is unset")?;
    let sessions = scan_applications_in(&[sessions_dir.to_path_buf()])
        .into_iter()
        .filter(|app| !app.terminal && app.build_command().is_some())
        .collect::<Vec<_>>();
    if sessions.is_empty() {
        return Err(format!("no usable sessions in {}", sessions_dir.display()));
    }
    let (bundle, wall, avatar) = sync::load(cache).unwrap_or_default();
    let (connection, mut queue, mut ui) = UiState::connect_greeter(&bundle.font)?;
    if !ui.has_xdg_shell() {
        return Err("xdg-shell is not available".into());
    }
    queue.roundtrip(&mut ui).map_err(|err| err.to_string())?;
    ui.set_accessibility(bundle.font_scale, false);
    let (events_tx, events_rx) = channel::channel();
    let commands = ipc::start(&socket, events_tx)?;
    let mut event_loop: EventLoop<'static, Greeter> =
        EventLoop::try_new().map_err(|err| err.to_string())?;
    let signal = event_loop.get_signal();
    let (clock, delay) = ClockTime::now_and_duration_to_next_minute();
    let users = users()?;
    let mut greeter = Greeter {
        ui,
        connection: connection.clone(),
        signal,
        commands,
        bundle,
        wallpaper: sync::public_pixels(wall, 1920, false),
        avatar: sync::public_pixels(avatar, 96, true).map(|(w, _, data)| (w, data)),
        users,
        user: 0,
        sessions,
        session: 0,
        clock,
        size: (980, 680),
        input: TextInputState::new(true),
        keybinds: InputKeybindsConfig::default(),
        status: String::new(),
        error: false,
        prompt: String::new(),
        waiting: false,
        can_submit: false,
        started: false,
        confirm: None,
        power_child: None,
    };
    let handle = event_loop.handle();
    handle
        .insert_source(events_rx, |event, _, greeter| {
            if let channel::Event::Msg(event) = event {
                greeter.auth_event(event);
                greeter.draw();
            }
        })
        .map_err(|err| err.to_string())?;
    handle
        .insert_source(Timer::from_duration(delay), |_, _, greeter| {
            let (clock, delay) = ClockTime::now_and_duration_to_next_minute();
            greeter.clock = clock;
            greeter.draw();
            TimeoutAction::ToDuration(delay)
        })
        .map_err(|err| err.to_string())?;
    handle
        .insert_source(
            WaylandSource::new(connection, queue),
            |_, queue, greeter| {
                let count = queue.dispatch_pending(&mut greeter.ui)?;
                let mut changed = false;
                for event in greeter.ui.drain_events() {
                    changed |= greeter.input_event(event);
                }
                if changed && !greeter.started {
                    greeter.draw();
                }
                Ok(count)
            },
        )
        .map_err(|err| err.to_string())?;
    greeter.begin();
    greeter.draw();
    event_loop
        .run(None, &mut greeter, |_| {})
        .map_err(|err| err.to_string())?;
    if greeter.started {
        Ok(())
    } else {
        Err("login cancelled".into())
    }
}

struct Greeter {
    ui: UiState,
    connection: smithay_connection::Connection,
    signal: LoopSignal,
    commands: SyncSender<ipc::Command>,
    bundle: GreeterBundle,
    wallpaper: Option<Pixels>,
    avatar: Option<(u32, Arc<[u8]>)>,
    users: Vec<UserAccountState>,
    user: usize,
    sessions: Vec<DesktopApp>,
    session: usize,
    clock: ClockTime,
    size: (u32, u32),
    input: TextInputState,
    keybinds: InputKeybindsConfig,
    status: String,
    error: bool,
    prompt: String,
    waiting: bool,
    can_submit: bool,
    started: bool,
    confirm: Option<usize>,
    power_child: Option<Child>,
}

impl Greeter {
    fn send(&mut self, command: ipc::Command) {
        if self.commands.try_send(command).is_err() {
            self.waiting = false;
            self.error = true;
            self.status = "greetd connection unavailable".into();
        } else {
            self.waiting = true;
        }
    }

    fn begin(&mut self) {
        self.input.clear();
        self.can_submit = false;
        self.send(ipc::Command::Begin(self.users[self.user].username.clone()));
    }

    fn submit(&mut self) {
        if self.waiting {
            return;
        }
        self.status.clear();
        self.error = false;
        if !self.can_submit {
            self.begin();
            return;
        }
        // Move the allocation out of the field; the worker zeroizes it after framing.
        let password = Zeroizing::new(std::mem::take(&mut self.input.text));
        self.input.clear();
        self.send(ipc::Command::Reply(Some(password)));
    }

    fn auth_event(&mut self, event: ipc::Event) {
        self.waiting = false;
        match event {
            ipc::Event::Prompt(
                kind @ (ipc::AuthType::Visible | ipc::AuthType::Secret),
                message,
            ) => {
                self.input.clear();
                self.input.password_mode = matches!(kind, ipc::AuthType::Secret);
                self.can_submit = true;
                self.prompt = message;
            }
            ipc::Event::Prompt(kind @ (ipc::AuthType::Info | ipc::AuthType::Error), message) => {
                self.error = matches!(kind, ipc::AuthType::Error);
                self.status = message;
                self.send(ipc::Command::Reply(None));
            }
            ipc::Event::Authenticated => {
                self.can_submit = false;
                if let Some((program, args)) = self.sessions[self.session].build_command() {
                    self.send(ipc::Command::Start(
                        std::iter::once(program).chain(args).collect(),
                    ));
                }
            }
            ipc::Event::Rejected(message) => {
                let retry = self.can_submit;
                if !self.error || self.status.is_empty() {
                    self.status = message;
                }
                self.error = true;
                self.can_submit = false;
                if retry {
                    self.begin();
                }
            }
            ipc::Event::Failed(message) => {
                self.input.clear();
                self.can_submit = false;
                self.error = true;
                self.status = message;
            }
            ipc::Event::Started => {
                self.started = true;
                self.signal.stop();
            }
        }
    }

    fn select(&mut self, target: &str) -> bool {
        if self.waiting {
            return false;
        }
        match target {
            "user" => {
                self.user = (self.user + 1) % self.users.len();
                self.status.clear();
                self.error = false;
                self.begin();
            }
            "session" => self.session = (self.session + 1) % self.sessions.len(),
            "login" => self.submit(),
            _ => {
                let Some(i) = target
                    .strip_prefix("power:")
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|i| *i < POWERS.len())
                else {
                    return false;
                };
                if self.confirm.take() == Some(i) {
                    let active = self
                        .power_child
                        .as_mut()
                        .is_some_and(|child| child.try_wait().is_ok_and(|result| result.is_none()));
                    if !active {
                        self.power_child = Command::new("systemctl")
                            .arg(POWERS[i].1)
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                            .ok();
                    }
                } else {
                    self.confirm = Some(i);
                }
            }
        }
        true
    }

    fn input_event(&mut self, event: SystemEvent) -> bool {
        match event {
            SystemEvent::SurfaceResized {
                surface_id,
                width,
                height,
            } if surface_id == GREETER_SURFACE => {
                self.size = (width, height);
                true
            }
            SystemEvent::SurfaceClosed { surface_id } if surface_id == GREETER_SURFACE => {
                let _ = self.commands.try_send(ipc::Command::Cancel);
                self.signal.stop();
                false
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button: PointerButton::Left,
            } if surface_id == GREETER_SURFACE => self.select(&target_id),
            SystemEvent::KeyInput { surface_id, key }
                if surface_id == GREETER_SURFACE && key.pressed =>
            {
                self.key(key)
            }
            _ => false,
        }
    }

    fn key(&mut self, key: KeyEvent) -> bool {
        match key.keysym {
            0xff09 if key.modifiers.shift => self.select("user"),
            0xff09 => self.select("session"),
            0xff1b => {
                self.confirm = None;
                self.input.clear();
                if !self.waiting {
                    self.status.clear();
                    self.error = false;
                    self.begin();
                }
                true
            }
            _ if self.waiting => false,
            _ if key.keysym == 0xff0d || key.keysym == 0xff8d => {
                self.submit();
                true
            }
            _ if !self.can_submit => false,
            _ if self.input.text.len() >= 1024
                && key
                    .utf8
                    .as_ref()
                    .is_some_and(|utf8| !utf8.chars().any(char::is_control)) =>
            {
                false
            }
            _ => match self.input.handle_key(&key, &self.keybinds) {
                TextInputOutcome::Changed => {
                    self.status.clear();
                    self.error = false;
                    true
                }
                _ => false,
            },
        }
    }

    fn draw(&mut self) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let colors = &self.bundle.colors;
        let bg = Color::from_hex_or(&colors.surface, Color::rgba(31, 31, 40, 255));
        let mut commands = Vec::new();
        if let Some((width, height, data)) = &self.wallpaper {
            let scale = (w / *width as f32).max(h / *height as f32);
            let (iw, ih) = (*width as f32 * scale, *height as f32 * scale);
            commands.push(PaintCmd::Image {
                rect: Rect::new((w - iw) * 0.5, (h - ih) * 0.5, iw, ih),
                width: *width,
                height: *height,
                rgba_premul: data.clone(),
            });
            commands.push(PaintCmd::RoundedRect {
                rect: Rect::new(0.0, 0.0, w, h),
                radius: 0.0,
                fill: Some(bg.with_opacity(0.25)),
                stroke: None,
                stroke_width: 0.0,
            });
        }
        let locale = Locale::from_code(&self.bundle.locale).unwrap_or_default();
        let user = &self.users[self.user];
        let name = if user.real_name.is_empty() {
            &user.username
        } else {
            &user.real_name
        };
        let placeholder = if self.waiting {
            t(locale, I18nKey::LockUnlocking)
        } else if self.prompt.is_empty() {
            t(locale, I18nKey::LockPasswordPlaceholder)
        } else {
            &self.prompt
        };
        let card = paint_auth(
            &mut commands,
            AuthView {
                width: w,
                height: h,
                corner_radius: self.bundle.layout.overlay_corner_radius().max(9.0),
                dx: 0.0,
                clock: self.clock,
                display_name: name,
                initials: &user.initials,
                avatar: self.avatar.as_ref(),
                input: &self.input,
                placeholder,
                message: &self.status,
                error: self.error,
                colors,
            },
        );
        let mut targets = Vec::new();
        let mut button = |id: &str, text: String, rect: Rect, active: bool| {
            let fill = Color::from_hex_or(
                if active {
                    &colors.accent
                } else {
                    &colors.surface_container
                },
                bg,
            );
            let text_color = Color::from_hex_or(
                if active {
                    &colors.on_accent
                } else {
                    &colors.on_surface
                },
                Color::rgba(240, 240, 240, 255),
            );
            commands.push(PaintCmd::RoundedRect {
                rect,
                radius: 8.0,
                fill: Some(fill),
                stroke: Some(text_color.with_opacity(0.20)),
                stroke_width: 1.0,
            });
            commands.push(PaintCmd::RichText {
                rect,
                text,
                color: text_color,
                size: 13.0,
                bold: active,
                align: TextAlign::Center,
                max_lines: 1,
            });
            targets.push(HitTarget {
                rect,
                id: id.into(),
            });
        };
        let half = (card.w - 12.0) * 0.5;
        button(
            "user",
            format!("{}: {}  >", t(locale, I18nKey::GreeterUser), user.username),
            Rect::new(card.x, card.y - 44.0, half, 34.0),
            false,
        );
        button(
            "session",
            format!("{}  >", self.sessions[self.session].name),
            Rect::new(card.x + half + 12.0, card.y - 44.0, half, 34.0),
            false,
        );
        button(
            "login",
            t(locale, I18nKey::GreeterLogin).into(),
            Rect::new(
                card.x + card.w * 0.25,
                card.y + card.h + 7.0,
                card.w * 0.5,
                36.0,
            ),
            true,
        );
        for (i, (title, _)) in POWERS.iter().enumerate() {
            let y = (h - 50.0).max(card.y + card.h + 47.0);
            button(
                &format!("power:{i}"),
                t(
                    locale,
                    if self.confirm == Some(i) {
                        I18nKey::GreeterConfirm
                    } else {
                        *title
                    },
                )
                .into(),
                Rect::new(
                    card.x + i as f32 * card.w / 3.0,
                    y,
                    card.w / 3.0 - 5.0,
                    34.0,
                ),
                self.confirm == Some(i),
            );
        }
        let spec = SurfaceSpec {
            id: GREETER_SURFACE.into(),
            namespace: GREETER_SURFACE.into(),
            output: None,
            layer: Default::default(),
            keyboard_interactivity: KeyboardMode::Exclusive,
            anchor: kaze_core::Anchor::empty(),
            exclusive_zone: 0,
            width: self.size.0,
            height: self.size.1,
            margin: Default::default(),
            corner_radius: 0.0,
            background: bg,
            border_color: Color::TRANSPARENT,
            border_width: 0.0,
            commands,
            hit_targets: targets,
            animating: false,
            input_regions: None,
            ime_cursor_rect: None,
            track_pointer_motion: false,
        };
        self.ui.sync_surfaces(vec![spec], DirtyFlags::ALL, false);
        let _ = self.connection.flush();
    }
}

fn users() -> Result<Vec<UserAccountState>, String> {
    let raw = std::fs::read_to_string("/etc/passwd").map_err(|err| err.to_string())?;
    let users: Vec<_> = raw
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split(':').collect();
            let [user, _, uid, _, name, _, shell] = fields.as_slice() else {
                return None;
            };
            let uid = uid.parse::<u32>().ok()?;
            ((1000..60000).contains(&uid)
                && !shell.ends_with("nologin")
                && !shell.ends_with("/false"))
            .then(|| UserAccountState::from_username(*user, name.split(',').next().unwrap_or("")))
        })
        .collect();
    if users.is_empty() {
        Err("no login users found".into())
    } else {
        Ok(users)
    }
}

// Keep the Wayland types sourced from the same Smithay client as kaze-ui.
use smithay_client_toolkit::reexports::client as smithay_connection;
