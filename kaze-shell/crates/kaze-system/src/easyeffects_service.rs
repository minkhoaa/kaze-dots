use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEffectsProfileKind {
    Output,
    Input,
}

pub type ProfileFeedback<'a> = dyn FnMut(AudioEffectsProfileKind, &str) + 'a;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EasyEffectsPresetConfig {
    pub output_profiles: Vec<String>,
    pub input_profiles: Vec<String>,
    pub last_loaded_output_preset: String,
    pub last_loaded_input_preset: String,
}

pub fn is_protocol_safe_preset_name(name: &str) -> bool {
    !name.contains(':') && !name.contains('\r') && !name.contains('\n')
}

fn push_unique_profile(profiles: &mut Vec<String>, seen: &mut HashSet<String>, name: &str) {
    let trimmed = name.trim();
    if trimmed.is_empty() || !is_protocol_safe_preset_name(trimmed) {
        return;
    }
    if seen.insert(trimmed.to_string()) {
        profiles.push(trimmed.to_string());
    }
}

fn preset_name_from_usage_entry(entry: &str) -> &str {
    entry.split(':').next().unwrap_or(entry).trim()
}

fn append_comma_separated_preset_names(
    profiles: &mut Vec<String>,
    seen: &mut HashSet<String>,
    value: &str,
    strip_usage_count: bool,
) {
    for item in value.split(',') {
        let name = if strip_usage_count {
            preset_name_from_usage_entry(item)
        } else {
            item.trim()
        };
        push_unique_profile(profiles, seen, name);
    }
}

pub fn read_easyeffects_preset_config(file: &Path) -> EasyEffectsPresetConfig {
    let mut result = EasyEffectsPresetConfig::default();
    let Ok(content) = fs::read_to_string(file) else {
        return result;
    };
    let mut seen_outputs = HashSet::new();
    let mut seen_inputs = HashSet::new();
    let mut section = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].to_string();
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let value = raw_value.trim();

        if key == "lastLoadedOutputPreset" {
            result.last_loaded_output_preset = value.to_string();
            push_unique_profile(&mut result.output_profiles, &mut seen_outputs, value);
        } else if key == "lastLoadedInputPreset" {
            result.last_loaded_input_preset = value.to_string();
            push_unique_profile(&mut result.input_profiles, &mut seen_inputs, value);
        } else if section == "StreamOutputs" {
            if key == "usedPresets" {
                append_comma_separated_preset_names(
                    &mut result.output_profiles,
                    &mut seen_outputs,
                    value,
                    true,
                );
            } else if key == "mostUsedPresets" {
                append_comma_separated_preset_names(
                    &mut result.output_profiles,
                    &mut seen_outputs,
                    value,
                    false,
                );
            }
        } else if section == "StreamInputs" {
            if key == "usedPresets" {
                append_comma_separated_preset_names(
                    &mut result.input_profiles,
                    &mut seen_inputs,
                    value,
                    true,
                );
            } else if key == "mostUsedPresets" {
                append_comma_separated_preset_names(
                    &mut result.input_profiles,
                    &mut seen_inputs,
                    value,
                    false,
                );
            }
        }
    }

    result
}

fn append_preset_files_from_dir(
    profiles: &mut Vec<String>,
    seen: &mut HashSet<String>,
    dir: &Path,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            push_unique_profile(profiles, seen, stem);
        }
    }
}

fn home_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn append_colon_separated_roots(roots: &mut Vec<PathBuf>, dirs: &str, app_dir: &str) {
    for item in dirs.split(':') {
        if !item.is_empty() {
            roots.push(PathBuf::from(item).join(app_dir));
        }
    }
}

fn easyeffects_config_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(xdg).join("easyeffects"));
    } else if let Some(home) = home_path() {
        roots.push(home.join(".config/easyeffects"));
    }
    let dirs = std::env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/etc/xdg".to_string());
    append_colon_separated_roots(&mut roots, &dirs, "easyeffects");
    if let Some(home) = home_path() {
        roots.push(home.join(".var/app/com.github.wwmm.easyeffects/config/easyeffects"));
    }
    roots
}

fn easyeffects_data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(xdg).join("easyeffects"));
    } else if let Some(home) = home_path() {
        roots.push(home.join(".local/share/easyeffects"));
    }
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    append_colon_separated_roots(&mut roots, &dirs, "easyeffects");
    if let Some(home) = home_path() {
        roots.push(home.join(".var/app/com.github.wwmm.easyeffects/data/easyeffects"));
    }
    roots
}

pub fn parse_effects_profile_kind(value: &str) -> Option<AudioEffectsProfileKind> {
    match value.trim() {
        "output" | "out" | "sink" => Some(AudioEffectsProfileKind::Output),
        "input" | "in" | "source" | "mic" => Some(AudioEffectsProfileKind::Input),
        _ => None,
    }
}

pub fn effects_profile_kind_name(kind: AudioEffectsProfileKind) -> &'static str {
    match kind {
        AudioEffectsProfileKind::Input => "input",
        AudioEffectsProfileKind::Output => "output",
    }
}

fn available_effects_profiles_suffix(profiles: &[String]) -> String {
    if profiles.is_empty() {
        return "\n".to_string();
    }
    let mut suffix = String::from("; available:");
    for profile in profiles {
        suffix.push(' ');
        suffix.push_str(profile);
    }
    suffix.push('\n');
    suffix
}

pub fn default_server_path() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime_dir).join("EasyEffectsServer");
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/run/user/{uid}/EasyEffectsServer"))
}

fn exchange_server_command(
    server_path: &Path,
    command: &str,
    read_response: bool,
) -> Option<String> {
    let mut stream = UnixStream::connect(server_path).ok()?;
    let mut payload = String::with_capacity(command.len() + 1);
    payload.push_str(command);
    payload.push('\n');
    stream.write_all(payload.as_bytes()).ok()?;

    if !read_response {
        return Some(String::new());
    }

    let _ = stream.shutdown(Shutdown::Write);
    let mut response = Vec::new();
    let mut buffer = [0u8; 512];
    let mut received_response = false;
    loop {
        let mut pfd = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN | libc::POLLHUP,
            revents: 0,
        };
        let poll_rc = unsafe { libc::poll(&mut pfd, 1, 250) };
        if poll_rc < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if poll_rc == 0 {
            break;
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                received_response = true;
                response.extend_from_slice(&buffer[..n]);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if !received_response {
        return None;
    }
    Some(String::from_utf8_lossy(&response).into_owned())
}

fn load_preset_command(kind: AudioEffectsProfileKind, profile: &str) -> String {
    format!("load_preset:{}:{profile}", effects_profile_kind_name(kind))
}

fn get_last_loaded_preset_command(kind: AudioEffectsProfileKind) -> String {
    format!("get_last_loaded_preset:{}", effects_profile_kind_name(kind))
}

pub struct EasyEffectsService {
    server_path: PathBuf,
    data_roots: Option<Vec<PathBuf>>,
    config_roots: Option<Vec<PathBuf>>,
    output_effects_profiles: Vec<String>,
    input_effects_profiles: Vec<String>,
    active_output_effects_profile: Option<String>,
    active_input_effects_profile: Option<String>,
    change_callback: Option<Box<dyn FnMut() + Send>>,
}

impl Default for EasyEffectsService {
    fn default() -> Self {
        Self::new()
    }
}

impl EasyEffectsService {
    pub fn new() -> Self {
        Self {
            server_path: default_server_path(),
            data_roots: None,
            config_roots: None,
            output_effects_profiles: Vec::new(),
            input_effects_profiles: Vec::new(),
            active_output_effects_profile: None,
            active_input_effects_profile: None,
            change_callback: None,
        }
    }

    pub fn with_paths(
        server_path: PathBuf,
        data_roots: Vec<PathBuf>,
        config_roots: Vec<PathBuf>,
    ) -> Self {
        Self {
            server_path,
            data_roots: Some(data_roots),
            config_roots: Some(config_roots),
            output_effects_profiles: Vec::new(),
            input_effects_profiles: Vec::new(),
            active_output_effects_profile: None,
            active_input_effects_profile: None,
            change_callback: None,
        }
    }

    pub fn set_change_callback(&mut self, callback: impl FnMut() + Send + 'static) {
        self.change_callback = Some(Box::new(callback));
    }

    pub fn effects_profiles(&self, kind: AudioEffectsProfileKind) -> &[String] {
        match kind {
            AudioEffectsProfileKind::Input => &self.input_effects_profiles,
            AudioEffectsProfileKind::Output => &self.output_effects_profiles,
        }
    }

    pub fn active_effects_profile(&self, kind: AudioEffectsProfileKind) -> &str {
        match kind {
            AudioEffectsProfileKind::Input => {
                self.active_input_effects_profile.as_deref().unwrap_or("")
            }
            AudioEffectsProfileKind::Output => {
                self.active_output_effects_profile.as_deref().unwrap_or("")
            }
        }
    }

    fn emit_changed(&mut self) {
        if let Some(callback) = self.change_callback.as_mut() {
            callback();
        }
    }

    fn is_running(&self) -> bool {
        self.server_path.exists()
    }

    fn resolved_data_roots(&self) -> Vec<PathBuf> {
        self.data_roots
            .clone()
            .unwrap_or_else(easyeffects_data_roots)
    }

    fn resolved_config_roots(&self) -> Vec<PathBuf> {
        self.config_roots
            .clone()
            .unwrap_or_else(easyeffects_config_roots)
    }

    fn discover_profiles(&self, kind: AudioEffectsProfileKind) -> Vec<String> {
        let mut profiles = Vec::new();
        let mut seen = HashSet::new();
        if !self.is_running() {
            return profiles;
        }
        let profile_dir = effects_profile_kind_name(kind);
        for root in self.resolved_data_roots() {
            append_preset_files_from_dir(&mut profiles, &mut seen, &root.join(profile_dir));
        }
        let found_data_profiles = !profiles.is_empty();
        if !found_data_profiles {
            for root in self.resolved_config_roots() {
                append_preset_files_from_dir(&mut profiles, &mut seen, &root.join(profile_dir));
                let config = read_easyeffects_preset_config(&root.join("db/easyeffectsrc"));
                let discovered = match kind {
                    AudioEffectsProfileKind::Input => &config.input_profiles,
                    AudioEffectsProfileKind::Output => &config.output_profiles,
                };
                for profile in discovered {
                    push_unique_profile(&mut profiles, &mut seen, profile);
                }
            }
        }
        profiles.sort_by_key(|a| a.to_ascii_lowercase());
        profiles
    }

    fn discover_active_profile(&self, kind: AudioEffectsProfileKind) -> String {
        if !self.is_running() {
            return String::new();
        }
        for root in self.resolved_config_roots() {
            let config = read_easyeffects_preset_config(&root.join("db/easyeffectsrc"));
            match kind {
                AudioEffectsProfileKind::Output if !config.last_loaded_output_preset.is_empty() => {
                    return config.last_loaded_output_preset;
                }
                AudioEffectsProfileKind::Input if !config.last_loaded_input_preset.is_empty() => {
                    return config.last_loaded_input_preset;
                }
                _ => {}
            }
        }
        String::new()
    }

    fn query_active_preset(&self, kind: AudioEffectsProfileKind) -> Option<String> {
        let response = exchange_server_command(
            &self.server_path,
            &get_last_loaded_preset_command(kind),
            true,
        )?;
        Some(response.trim().to_string())
    }

    pub fn refresh_profiles(&mut self) {
        let next_output = self.discover_profiles(AudioEffectsProfileKind::Output);
        let next_input = self.discover_profiles(AudioEffectsProfileKind::Input);
        if next_output == self.output_effects_profiles && next_input == self.input_effects_profiles
        {
            return;
        }
        self.output_effects_profiles = next_output;
        self.input_effects_profiles = next_input;
        self.emit_changed();
    }

    pub fn refresh_active_effects_profiles(&mut self) {
        let mut changed = false;
        for kind in [
            AudioEffectsProfileKind::Output,
            AudioEffectsProfileKind::Input,
        ] {
            let active = match self.query_active_preset(kind) {
                Some(preset) => preset,
                None => {
                    let discovered = self.discover_active_profile(kind);
                    if discovered.is_empty() {
                        continue;
                    }
                    discovered
                }
            };
            let cached = match kind {
                AudioEffectsProfileKind::Input => &mut self.active_input_effects_profile,
                AudioEffectsProfileKind::Output => &mut self.active_output_effects_profile,
            };
            if cached.as_deref() != Some(active.as_str()) {
                *cached = Some(active);
                changed = true;
            }
        }
        if changed {
            self.emit_changed();
        }
    }

    pub fn load_effects_profile(&mut self, kind: AudioEffectsProfileKind, profile: &str) -> bool {
        let trimmed = profile.trim();
        if trimmed.is_empty() || !is_protocol_safe_preset_name(trimmed) {
            return false;
        }
        if exchange_server_command(
            &self.server_path,
            &load_preset_command(kind, trimmed),
            false,
        )
        .is_none()
        {
            return false;
        }
        let Some(active_preset) = self.query_active_preset(kind) else {
            return false;
        };
        if active_preset != trimmed {
            return false;
        }
        let cached = match kind {
            AudioEffectsProfileKind::Input => &mut self.active_input_effects_profile,
            AudioEffectsProfileKind::Output => &mut self.active_output_effects_profile,
        };
        let changed = cached.as_deref() != Some(active_preset.as_str());
        *cached = Some(active_preset);
        if changed {
            self.emit_changed();
        }
        true
    }

    pub fn handle_ipc_effects_profile_set(
        &mut self,
        args: &str,
        mut feedback: Option<&mut ProfileFeedback<'_>>,
    ) -> String {
        let Some((kind_arg, rest)) = args.split_once(' ') else {
            return "error: effects-profile-set requires <output|input> <profile>\n".to_string();
        };
        let Some(kind) = parse_effects_profile_kind(kind_arg) else {
            return "error: effects-profile-set requires <output|input> <profile>\n".to_string();
        };
        let profile = rest.trim();
        if profile.is_empty() {
            return "error: profile required\n".to_string();
        }
        self.refresh_profiles();
        let profiles = self.effects_profiles(kind).to_vec();
        if profiles.is_empty() {
            return format!(
                "error: no EasyEffects {} profiles found\n",
                effects_profile_kind_name(kind)
            );
        }
        if !profiles.iter().any(|p| p == profile) {
            return format!(
                "error: unknown EasyEffects {} profile \"{profile}\"{}",
                effects_profile_kind_name(kind),
                available_effects_profiles_suffix(&profiles)
            );
        }
        if !self.load_effects_profile(kind, profile) {
            return format!(
                "error: failed to set EasyEffects {} profile (is EasyEffects running?)\n",
                effects_profile_kind_name(kind)
            );
        }
        if let Some(cb) = feedback.as_mut() {
            cb(kind, profile);
        }
        "ok\n".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn parses_easyeffectsrc_and_exchanges_presets_over_unix_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_root = dir.path().join("cfg");
        let data_root = dir.path().join("data");
        fs::create_dir_all(cfg_root.join("db")).expect("db");
        fs::create_dir_all(data_root.join("output")).expect("output");
        fs::write(data_root.join("output/Studio.json"), "{}").expect("studio");
        fs::write(data_root.join("output/Bass.json"), "{}").expect("bass");
        fs::write(
            cfg_root.join("db/easyeffectsrc"),
            "lastLoadedOutputPreset=Bass\n[StreamInputs]\nusedPresets=Voice:4,Podcast:2\n",
        )
        .expect("rc");

        let parsed = read_easyeffects_preset_config(&cfg_root.join("db/easyeffectsrc"));
        assert_eq!(parsed.last_loaded_output_preset, "Bass");
        assert_eq!(parsed.input_profiles, vec!["Voice", "Podcast"]);

        let socket_path = dir.path().join("EasyEffectsServer");
        let listener = UnixListener::bind(&socket_path).expect("bind");
        let active_state = Arc::new(Mutex::new(String::from("Bass")));
        let state_server = Arc::clone(&active_state);

        let handle = thread::spawn(move || {
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = io::BufReader::new(stream.try_clone().expect("clone"));
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() {
                    let cmd = line.trim();
                    if let Some(name) = cmd.strip_prefix("load_preset:output:") {
                        if let Ok(mut guard) = state_server.lock() {
                            *guard = name.to_string();
                        }
                    } else if cmd == "get_last_loaded_preset:output" {
                        let current = state_server.lock().expect("lock").clone();
                        let _ = stream.write_all(format!("{current}\n").as_bytes());
                    }
                }
            }
        });

        let mut service =
            EasyEffectsService::with_paths(socket_path, vec![data_root], vec![cfg_root]);
        service.refresh_profiles();
        assert_eq!(
            service.effects_profiles(AudioEffectsProfileKind::Output),
            &["Bass".to_string(), "Studio".to_string()]
        );

        let reply = service.handle_ipc_effects_profile_set("output Studio", None);
        assert_eq!(reply, "ok\n");
        assert_eq!(
            service.active_effects_profile(AudioEffectsProfileKind::Output),
            "Studio"
        );
        let _ = service.query_active_preset(AudioEffectsProfileKind::Output);
        let _ = handle.join();
    }
}
