#![deny(clippy::unwrap_used)]

mod ipc;
mod sync;

pub use sync::{export, verify, SyncSource};

use calloop::channel;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopSignal};
use calloop_wayland_source::WaylandSource;
use kaze_core::config::InputKeybindsConfig;
use kaze_core::design::{BackgroundRole, ColorRole, ComponentId, ControlState, DesignTokens};
use kaze_core::desktop::{scan_applications_in, DesktopApp};
use kaze_core::surface::GREETER_SURFACE;
use kaze_core::{
    t, ClockTime, Color, CornerRadii, DirtyFlags, HitTarget, I18nKey, KeyEvent, KeyboardMode,
    PaintCmd, PointerButton, Rect, SurfaceSpec, SystemEvent, TextInputOutcome, TextInputState,
    UserAccountState,
};
use kaze_lock::auth_view::{paint_auth, AuthView};
use kaze_ui::primitives::{self, Button, Content, Control};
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
    let sync::Loaded {
        bundle,
        design,
        wallpaper,
        avatar,
    } = sync::load(cache).unwrap_or_default();
    let (connection, mut queue, mut ui) =
        UiState::connect_greeter(&bundle.font, &bundle.sans_font, &bundle.clock_font)?;
    if !ui.has_xdg_shell() {
        return Err("xdg-shell is not available".into());
    }
    queue.roundtrip(&mut ui).map_err(|err| err.to_string())?;
    ui.set_accessibility(bundle.font_scale, design.high_contrast);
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
        design,
        wallpaper: sync::public_pixels(wallpaper, 1920, false),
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
        button_hits: Vec::new(),
        hovered: None,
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
    design: DesignTokens,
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
    button_hits: Vec<HitTarget>,
    hovered: Option<String>,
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
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == GREETER_SURFACE =>
            {
                let hovered = self
                    .button_hits
                    .iter()
                    .find(|target| target.rect.contains(x, y));
                if self.hovered.as_deref() == hovered.map(|target| target.id.as_str()) {
                    return false;
                }
                self.hovered = hovered.map(|target| target.id.clone());
                true
            }
            SystemEvent::PointerLeave { surface_id } if surface_id == GREETER_SURFACE => {
                self.hovered.take().is_some()
            }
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
        let design = &self.design;
        let bg = design.color(ColorRole::Background(BackgroundRole::Base));
        let gap = design.geometry.item_gap.0;
        let action = design
            .components
            .metrics(ComponentId::PrimaryButton)
            .height
            .0;
        let selector = design.components.metrics(ComponentId::ListRow).height.0;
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
            primitives::draw_frame(
                &mut commands,
                Rect::new(0.0, 0.0, w, h),
                CornerRadii::default(),
                design.color(ColorRole::Background(BackgroundRole::Scrim)),
                Color::TRANSPARENT,
                0,
                Color::TRANSPARENT,
            );
        }
        let user = &self.users[self.user];
        let name = if user.real_name.is_empty() {
            &user.username
        } else {
            &user.real_name
        };
        let placeholder = if self.waiting {
            t(I18nKey::LockUnlocking)
        } else if self.prompt.is_empty() {
            t(I18nKey::LockPasswordPlaceholder)
        } else {
            &self.prompt
        };
        let card = paint_auth(
            &mut commands,
            AuthView {
                width: w,
                height: h,
                top_reserve: selector,
                bottom_reserve: action * 2.0 + gap * 3.0,
                dx: 0.0,
                clock: self.clock,
                display_name: name,
                initials: &user.initials,
                avatar: self.avatar.as_ref(),
                input: &self.input,
                placeholder,
                message: &self.status,
                error: self.error,
                badge: None,
                waiting: self.waiting,
                design,
            },
        );
        let mut targets = Vec::new();
        let mut button = |id: &str, text: String, rect: Rect, variant: Button| {
            let control = Control::new(rect, BackgroundRole::Modal).with_state(ControlState {
                hovered: self.hovered.as_deref() == Some(id),
                disabled: self.waiting,
                ..Default::default()
            });
            let layout = primitives::draw_button(
                &mut commands,
                design,
                control,
                variant,
                Content {
                    text: &text,
                    icon: None,
                },
            );
            targets.extend(layout.hit_target(id));
        };
        let half = (card.w - gap).max(0.0) * 0.5;
        let selector_y = (card.y - selector - gap).max(0.0);
        button(
            "user",
            format!("{}: {}  >", t(I18nKey::GreeterUser), user.username),
            Rect::new(card.x, selector_y, half, selector),
            Button::Secondary,
        );
        button(
            "session",
            format!("{}  >", self.sessions[self.session].name),
            Rect::new(card.x + half + gap, selector_y, half, selector),
            Button::Secondary,
        );
        button(
            "login",
            t(I18nKey::GreeterLogin).into(),
            Rect::new(
                card.x + card.w * 0.25,
                card.y + card.h + gap,
                card.w * 0.5,
                action,
            ),
            Button::Primary,
        );
        for (i, (title, _)) in POWERS.iter().enumerate() {
            let y = h - action - gap;
            let column = (card.w - gap * 2.0).max(0.0) / POWERS.len() as f32;
            button(
                &format!("power:{i}"),
                t(if self.confirm == Some(i) {
                    I18nKey::GreeterConfirm
                } else {
                    *title
                })
                .into(),
                Rect::new(card.x + i as f32 * (column + gap), y, column, action),
                if self.confirm == Some(i) {
                    Button::DangerArmed
                } else {
                    Button::Secondary
                },
            );
        }
        self.button_hits.clone_from(&targets);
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
            track_pointer_motion: true,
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
