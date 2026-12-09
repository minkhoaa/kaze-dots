use kaze_core::util::file_utils::read_regular_file_bounded;
use kaze_security::SecureBuffer;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub type StringMap = BTreeMap<String, String>;
const UI: &str = "VPN Plugin UI";
const LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Plugin {
    pub service: String,
    pub dialog: PathBuf,
    pub external_ui: bool,
    pub supports_hints: bool,
}

pub struct Request {
    pub uuid: String,
    pub name: String,
    pub service: String,
    pub flags: u32,
    pub hints: Vec<String>,
    pub data: StringMap,
    pub secrets: StringMap,
}

impl Drop for Request {
    fn drop(&mut self) {
        for value in self.secrets.values_mut() {
            SecureBuffer::zeroize_string(value);
        }
    }
}

pub struct Field {
    pub key: String,
    pub label: String,
    pub value: String,
    pub secret: bool,
    pub echo: bool,
}

impl Drop for Field {
    fn drop(&mut self) {
        SecureBuffer::zeroize_string(&mut self.value);
    }
}

#[derive(Default)]
pub struct Prompt {
    pub title: String,
    pub message: String,
    pub fields: Vec<Field>,
    pub known: StringMap,
}

impl Drop for Prompt {
    fn drop(&mut self) {
        for value in self.known.values_mut() {
            SecureBuffer::zeroize_string(value);
        }
    }
}

fn unescape(value: &str) -> io::Result<String> {
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        result.push(if ch != '\\' {
            ch
        } else {
            match chars.next() {
                Some('s') => ' ',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('n') => '\n',
                Some('\\') => '\\',
                Some(';') => ';',
                _ => return Err(io::Error::other("Invalid key file escape")),
            }
        });
    }
    Ok(result)
}

fn key_file(text: &str) -> io::Result<Vec<(String, StringMap)>> {
    let mut groups: Vec<(String, StringMap)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(group) = line
            .trim_end()
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            if group.is_empty() || groups.iter().any(|(name, _)| name == group) {
                return Err(io::Error::other("Invalid key file group"));
            }
            groups.push((group.into(), StringMap::new()));
        } else {
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| io::Error::other("Invalid key file property"))?;
            let (_, group) = groups
                .last_mut()
                .ok_or_else(|| io::Error::other("Key file property outside group"))?;
            group.insert(key.trim_end().into(), unescape(value.trim_start())?);
        }
    }
    Ok(groups)
}

fn flag(group: &StringMap, name: &str) -> bool {
    group
        .get(name)
        .is_some_and(|value| matches!(value.as_str(), "true" | "1"))
}

pub fn plugin_directories() -> Vec<PathBuf> {
    [
        "/etc/NetworkManager/VPN",
        "/usr/lib/NetworkManager/VPN",
        "/usr/lib64/NetworkManager/VPN",
        "/usr/local/lib/NetworkManager/VPN",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

struct ZeroizingString(String);

impl Drop for ZeroizingString {
    fn drop(&mut self) {
        SecureBuffer::zeroize_string(&mut self.0);
    }
}

pub fn find_plugin(service: &str, directories: &[PathBuf]) -> Option<Plugin> {
    if service.is_empty() {
        return None;
    }
    for directory in directories {
        let Ok(files) = std::fs::read_dir(directory) else {
            continue;
        };
        let mut files: Vec<_> = files
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "name")
            })
            .collect();
        files.sort();
        for file in files {
            let found = (|| {
                let raw = read_regular_file_bounded(&file, LIMIT as u64, false).ok()?;
                let data = String::from_utf8(raw).ok()?;
                let groups = key_file(&data).ok()?;
                let connection = &groups
                    .iter()
                    .find(|(group, _)| group == "VPN Connection")?
                    .1;
                let configured = connection.get("service")?;
                if configured != service
                    && !connection
                        .get("aliases")
                        .is_some_and(|aliases| aliases.split(';').any(|alias| alias == service))
                {
                    return None;
                }
                let gnome = &groups.iter().find(|(group, _)| group == "GNOME")?.1;
                let dialog = PathBuf::from(gnome.get("auth-dialog")?);
                dialog.is_absolute().then(|| Plugin {
                    service: configured.clone(),
                    dialog,
                    external_ui: flag(gnome, "supports-external-ui-mode"),
                    supports_hints: flag(gnome, "supports-hints"),
                })
            })();
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

pub fn dialog_input(request: &Request) -> io::Result<String> {
    let cap = request
        .data
        .iter()
        .chain(request.secrets.iter())
        .map(|(k, v)| k.len() + v.len() + 32)
        .sum::<usize>()
        + 16;
    let mut input = String::with_capacity(cap);
    for (prefix, entries) in [("DATA", &request.data), ("SECRET", &request.secrets)] {
        for (key, value) in entries {
            if key.contains(['\r', '\n', '\0']) || value.contains(['\r', '\n', '\0']) {
                SecureBuffer::zeroize_string(&mut input);
                return Err(io::Error::other("Invalid VPN dialog field"));
            }
            let _ = write!(input, "{prefix}_KEY={key}\n{prefix}_VAL={value}\n\n");
        }
    }
    input.push_str("DONE\n\nQUIT\n\n");
    Ok(input)
}

pub fn parse_external_ui(text: &str) -> io::Result<Prompt> {
    if text.trim().is_empty() {
        return Ok(Prompt::default());
    }
    let mut groups = key_file(text)?;
    let index = groups
        .iter()
        .position(|(name, properties)| {
            name == UI && properties.get("Version").is_some_and(|value| value == "2")
        })
        .ok_or_else(|| io::Error::other("Unsupported VPN dialog version"))?;
    let (_, mut ui) = groups.remove(index);
    let mut prompt = Prompt {
        title: ui.remove("Title").unwrap_or_default(),
        message: ui.remove("Description").unwrap_or_default(),
        fields: Vec::new(),
        known: StringMap::new(),
    };
    for (key, mut group) in groups {
        let value = group.remove("Value").unwrap_or_default();
        if flag(&group, "ShouldAsk") {
            prompt.fields.push(Field {
                key,
                label: group.remove("Label").unwrap_or_default(),
                value,
                secret: flag(&group, "IsSecret"),
                echo: flag(&group, "ForceEcho"),
            });
        } else if !value.is_empty() {
            prompt.known.insert(key, value);
        }
    }
    Ok(prompt)
}

pub fn parse_legacy(text: &str) -> StringMap {
    let mut remaining = text;
    let mut result = StringMap::new();
    while !remaining.is_empty() {
        let Some(key_end) = remaining.find('\n') else {
            break;
        };
        let key = &remaining[..key_end];
        if key.is_empty() {
            break;
        }
        remaining = &remaining[key_end + 1..];
        let value_end = remaining.find('\n');
        let value = value_end.map_or(remaining, |end| &remaining[..end]);
        result.insert(key.into(), value.into());
        let Some(value_end) = value_end else {
            break;
        };
        remaining = &remaining[value_end + 1..];
    }
    result
}

pub async fn run(plugin: &Plugin, request: &Request) -> io::Result<Prompt> {
    if !Path::new(&plugin.dialog).is_absolute() {
        return Err(io::Error::other("VPN dialog path must be absolute"));
    }
    let input = ZeroizingString(dialog_input(request)?);
    let mut command = Command::new(&plugin.dialog);
    command.args([
        "-u",
        &request.uuid,
        "-n",
        &request.name,
        "-s",
        &request.service,
    ]);
    if plugin.external_ui {
        command.arg("--external-ui-mode");
    }
    if request.flags & 1 != 0 {
        command.arg("-i");
    }
    if request.flags & 2 != 0 {
        command.arg("-r");
    }
    if plugin.supports_hints {
        for hint in request.hints.iter().take(64) {
            command.args(["-t", hint]);
        }
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("Missing VPN dialog stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Missing VPN dialog stdout"))?;
    let ((), output) = tokio::time::timeout(Duration::from_secs(180), async {
        tokio::try_join!(
            async {
                stdin.write_all(input.0.as_bytes()).await?;
                stdin.shutdown().await
            },
            async {
                let mut output = ZeroizingString(String::new());
                stdout
                    .take((LIMIT + 1) as u64)
                    .read_to_string(&mut output.0)
                    .await?;
                if output.0.len() > LIMIT {
                    return Err(io::Error::other("VPN dialog output exceeds limit"));
                }
                if !child.wait().await?.success() {
                    return Err(io::Error::other("VPN authentication dialog failed"));
                }
                Ok(output)
            }
        )
    })
    .await??;
    if plugin.external_ui {
        parse_external_ui(&output.0)
    } else {
        Ok(Prompt {
            title: String::new(),
            message: String::new(),
            fields: Vec::new(),
            known: parse_legacy(&output.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_ui_retains_dynamic_fields_and_known_secrets() -> io::Result<()> {
        let prompt = parse_external_ui("[VPN Plugin UI]\nVersion=2\nDescription=Check\\sdevice\n[auth:otp]\nShouldAsk=true\nIsSecret=true\nLabel=Code\n[password]\nValue=existing\n")?;
        assert_eq!(prompt.message, "Check device");
        assert_eq!(prompt.fields.len(), 1);
        assert_eq!(prompt.fields[0].key, "auth:otp");
        assert!(prompt.fields[0].secret);
        assert_eq!(
            prompt.known.get("password").map(String::as_str),
            Some("existing")
        );
        assert!(parse_external_ui("[VPN Plugin UI]\nVersion=1\n").is_err());
        Ok(())
    }

    #[test]
    fn dialog_input_formats_without_control_chars() -> io::Result<()> {
        let mut req = Request {
            uuid: "u".into(),
            name: "n".into(),
            service: "s".into(),
            flags: 0,
            hints: Vec::new(),
            data: StringMap::from([("gateway".into(), "vpn.example".into())]),
            secrets: StringMap::from([("password".into(), "s3cr3t".into())]),
        };
        let encoded = dialog_input(&req)?;
        assert_eq!(
            encoded,
            "DATA_KEY=gateway\nDATA_VAL=vpn.example\n\nSECRET_KEY=password\nSECRET_VAL=s3cr3t\n\nDONE\n\nQUIT\n\n"
        );
        req.secrets.insert("bad".into(), "line1\nline2".into());
        assert!(dialog_input(&req).is_err());
        Ok(())
    }
}
