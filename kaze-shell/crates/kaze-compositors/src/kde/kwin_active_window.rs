use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::wire::single_line;
use crate::workspace_backend::{WindowMinimizeState, WorkspaceWindow};

pub const BUS: &str = "dev.kaze.KWinActiveWindow";
pub const PATH: &str = "/dev/kaze_shell/KWinActiveWindow";
pub const KWIN_BUS: &str = "org.kde.KWin";
pub const SCRIPTING_PATH: &str = "/Scripting";
pub const SCRIPTING_INTERFACE: &str = "org.kde.kwin.Scripting";
pub const SCRIPT_LABEL: &str = "kaze-active-window";

pub const SCRIPT: &str = r#"
const bus = 'dev.kaze.KWinActiveWindow';
const path = '/dev/kaze_shell/KWinActiveWindow';
const clean = s => String(s || '').replace(/[\x1e\x1f]/g, ' ');
const uuid = w => w.internalId === undefined ? '' : String(w.internalId);
function track(w) {
    return w && w.normalWindow && !w.skipTaskbar && !w.dock && !w.desktopWindow && !w.tooltip &&
        !w.notification && !w.dialog && !w.splash && !w.utility && !w.dropdownMenu && !w.popupMenu &&
        (w.resourceClass || w.caption || '').toLowerCase() !== 'kaze-shell';
}
function desktopId(d) {
    const id = String(d.id || '');
    try {
        const ids = virtualDesktopInfo.desktopIds;
        if (ids && !ids.includes(id) && +id > 0 && +id <= ids.length) return String(ids[+id - 1]);
    } catch (e) {}
    return id;
}
function notify(w) {
    if (!w || track(w)) callDBus(bus, path, bus, 'notifyActiveWindow', w ? w.caption || '' : '',
        w ? w.resourceClass || '' : '', w ? uuid(w) : '');
}
function snapshot() {
    const rows = workspace.windowList().filter(w => track(w) && uuid(w)).map(w => [uuid(w),
        w.resourceClass, w.caption, w.onAllDesktops ? '*' : (w.desktops || []).map(desktopId).join(','),
        w.output ? w.output.name : '', String(w.minimized), String(w.minimizable)].map(clean).join('\x1e'));
    callDBus(bus, path, bus, 'notifyWindowList', rows.join('\x1f'));
}
function wire(w) {
    if (w.captionChanged) w.captionChanged.connect(() => { if (workspace.activeWindow === w) notify(w); snapshot(); });
    for (const key of ['desktopsChanged','outputChanged','minimizedChanged','minimizeableChanged']) {
        if (w[key]) w[key].connect(snapshot);
    }
}
workspace.windowActivated.connect(notify);
workspace.windowAdded.connect(w => { wire(w); snapshot(); });
workspace.windowRemoved.connect(snapshot);
workspace.windowList().forEach(wire);
notify(workspace.activeWindow);
snapshot();
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Window {
    info: WorkspaceWindow,
    desktops: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ActiveWindow {
    pub focused: Option<WorkspaceWindow>,
    windows: Vec<Window>,
}

fn shell(app: &str, title: &str) -> bool {
    app.eq_ignore_ascii_case("kaze-shell")
        || (app.is_empty() && title.eq_ignore_ascii_case("kaze-shell"))
}

impl ActiveWindow {
    pub fn notify_active(&mut self, caption: &str, app: &str, uuid: &str) -> bool {
        let title = single_line(caption);
        if shell(app, &title) {
            return false;
        }
        let next = (!caption.is_empty() || !app.is_empty()).then(|| WorkspaceWindow {
            window_id: if uuid.is_empty() {
                format!("{app}:{title}")
            } else {
                uuid.to_owned()
            },
            app_id: app.into(),
            title,
            ..Default::default()
        });
        let changed = next != self.focused;
        self.focused = next;
        changed
    }

    pub fn notify_windows(&mut self, value: &str) -> bool {
        let next: Vec<_> = value
            .split('\x1f')
            .filter_map(|row| {
                let fields: Vec<_> = row.split('\x1e').collect();
                let [uuid, app, caption, desktop, output, minimized, minimizable] =
                    fields.as_slice()
                else {
                    return None;
                };
                let title = single_line(caption);
                if uuid.is_empty() || shell(app, &title) {
                    return None;
                }
                let minimize_state = minimized
                    .parse::<bool>()
                    .ok()
                    .zip(minimizable.parse::<bool>().ok())
                    .map(|(minimized, minimizable)| WindowMinimizeState {
                        minimized,
                        minimizable,
                    });
                let desktops = if desktop.is_empty() || *desktop == "*" {
                    vec![]
                } else {
                    desktop.split(',').map(str::to_owned).collect()
                };
                Some(Window {
                    desktops,
                    info: WorkspaceWindow {
                        window_id: (*uuid).into(),
                        app_id: (*app).into(),
                        output: (*output).into(),
                        title,
                        minimize_state,
                        ..Default::default()
                    },
                })
            })
            .collect();
        let changed = next != self.windows;
        self.windows = next;
        changed
    }

    pub fn windows(&self, output: Option<&str>) -> Vec<WorkspaceWindow> {
        self.windows
            .iter()
            .filter(|win| {
                output.is_none_or(|out| win.info.output.is_empty() || win.info.output == out)
            })
            .flat_map(|win| {
                if win.desktops.is_empty() {
                    return vec![win.info.clone()];
                }
                win.desktops
                    .iter()
                    .map(|desktop| WorkspaceWindow {
                        workspace_key: desktop.clone(),
                        ..win.info.clone()
                    })
                    .collect()
            })
            .collect()
    }
}

pub trait ScriptingBus {
    fn export_notifications(&mut self, bus: &str, path: &str) -> io::Result<()>;
    fn unexport_notifications(&mut self);
    fn unload(&mut self, label: &str) -> io::Result<()>;
    fn load(&mut self, path: &Path, label: &str) -> io::Result<i32>;
    fn start(&mut self) -> io::Result<()>;
    fn run(&mut self, script_id: i32) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub struct ScriptSession {
    installed: bool,
    serial: u64,
}

impl ScriptSession {
    pub fn start(&mut self, bus: &mut impl ScriptingBus, state_dir: &Path) -> io::Result<()> {
        if self.installed {
            return Ok(());
        }
        let path = state_dir.join("kwin-active-window.js");
        write_script(&path, SCRIPT)?;
        bus.export_notifications(BUS, PATH)?;
        let _ = bus.unload(SCRIPT_LABEL);
        let result = load(bus, &path, SCRIPT_LABEL)
            .or_else(|_| {
                let _ = bus.unload(SCRIPT_LABEL);
                load(bus, &path, SCRIPT_LABEL)
            })
            .and_then(|_| bus.start());
        if result.is_ok() {
            self.installed = true;
        } else {
            let _ = bus.unload(SCRIPT_LABEL);
            bus.unexport_notifications();
        }
        result
    }

    pub fn stop(&mut self, bus: &mut impl ScriptingBus) -> io::Result<()> {
        if !std::mem::take(&mut self.installed) {
            return Ok(());
        }
        let result = bus.unload(SCRIPT_LABEL);
        bus.unexport_notifications();
        result
    }

    pub fn run_action(
        &mut self,
        bus: &mut impl ScriptingBus,
        state_dir: &Path,
        source: &str,
    ) -> io::Result<()> {
        if !self.installed {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let label = format!("kaze-window-{}-{}", std::process::id(), self.serial);
        self.serial = self.serial.wrapping_add(1);
        let path = state_dir.join(format!("{label}.js"));
        write_script(&path, source)?;
        let result = load(bus, &path, &label).and_then(|id| bus.run(id));
        let unload = bus.unload(&label);
        let remove = std::fs::remove_file(&path);
        result.and(unload).and(remove)
    }
}

fn write_script(path: &Path, source: &str) -> io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(source.as_bytes())
}

fn load(bus: &mut impl ScriptingBus, path: &Path, label: &str) -> io::Result<i32> {
    let id = bus.load(path, label)?;
    if id < 0 {
        Err(io::Error::other("KWin rejected script"))
    } else {
        Ok(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    Focus,
    Close,
    Minimize,
}

fn js_string(value: &str) -> Option<String> {
    Some(
        serde_json::to_string(value)
            .ok()?
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029"),
    )
}

pub fn action_script(uuid: &str, app: &str, title: &str, action: WindowAction) -> Option<String> {
    if uuid.is_empty() && app.is_empty() && title.is_empty() {
        return None;
    }
    let uuid = js_string(uuid)?;
    let app = js_string(app)?;
    let title = js_string(title)?;
    let action = match action {
        WindowAction::Focus => "if (window.minimized) window.minimized = false; workspace.activeWindow = window;",
        WindowAction::Close => "if (typeof window.closeWindow === 'function') window.closeWindow(); else window.minimized = true;",
        WindowAction::Minimize => "if (window.minimizable) window.minimized = true;",
    };
    Some(format!("for (const window of workspace.windowList()) {{\n  if (!window || !window.normalWindow) continue;\n  const id = {uuid};\n  if (id ? String(window.internalId) === id : window.resourceClass === {app} && window.caption === {title}) {{\n    {action}\n    break;\n  }}\n}}\n"))
}
