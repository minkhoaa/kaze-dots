use kaze_core::plugin::{Permission, PluginInfo, PluginStatus};
use kaze_core::Config;
use kaze_ipc::{default_socket_path, send_request, IpcRequest, IpcResponse};
use kaze_plugin_rt::PluginStore;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage: kaze-shell plugin list [--json] | install <path|url> [--rev <tag|commit>] | enable <id> [--grant <ipc,http,exec,fs_state>] | disable <id> | reload <id|all> | remove <id>";

pub(super) fn run(args: &[String]) -> ExitCode {
    if matches!(
        args.first().map(String::as_str),
        None | Some("--help" | "-h")
    ) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match execute(args) {
        Ok(output) => {
            if !output.is_empty() {
                println!("{output}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("kaze-shell plugin: {error}");
            ExitCode::FAILURE
        }
    }
}

fn request(cmd: &str, args: Vec<String>) -> Result<IpcResponse, String> {
    let response = send_request(
        &default_socket_path()?,
        &IpcRequest {
            cmd: cmd.into(),
            args,
        },
    )?;
    if response.ok {
        Ok(response)
    } else {
        Err(response.message)
    }
}

fn execute(args: &[String]) -> Result<String, String> {
    let store = PluginStore::from_env()?;
    let raw: Vec<&str> = args.iter().map(String::as_str).collect();
    match raw.as_slice() {
        ["list"] | ["list", "--json"] => {
            // Read installed state even while the daemon is offline or still loading.
            let grants = store.grants()?;
            let available = store.list()?;
            let live = request("plugins-list", Vec::new())
                .ok()
                .and_then(|reply| reply.data)
                .unwrap_or_default();
            let infos: Vec<_> = available
                .into_iter()
                .map(|(id, source)| {
                    let granted = grants.get(&id).cloned().unwrap_or_default();
                    let info = match source {
                        Ok(source) => PluginInfo {
                            source_revision: Some(source.revision()),
                            version: source.manifest.version,
                            extension_points: source.manifest.extension_points,
                            permissions: source.manifest.permissions,
                            status: if grants.contains_key(&id) {
                                PluginStatus::Loading
                            } else {
                                PluginStatus::Disabled
                            },
                            id,
                            granted,
                        },
                        Err(reason) => PluginInfo {
                            id,
                            version: String::new(),
                            source_revision: None,
                            status: PluginStatus::Faulted { reason },
                            extension_points: BTreeSet::new(),
                            permissions: BTreeSet::new(),
                            granted,
                        },
                    };
                    let id = &info.id;
                    live.as_array()
                        .and_then(|rows| rows.iter().find(|row| row["id"].as_str() == Some(id)))
                        .filter(|_| grants.contains_key(id))
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!(info))
                })
                .collect();
            if args.len() == 2 {
                return serde_json::to_string_pretty(&infos).map_err(|err| err.to_string());
            }
            Ok(infos
                .iter()
                .map(|row| {
                    let id = row["id"].as_str().unwrap_or("");
                    let version = row["version"].as_str().unwrap_or("");
                    let state = row["state"].as_str().unwrap_or("");
                    let reason = row["reason"].as_str().unwrap_or("");
                    format!("{id} {version}\t{state} {reason}")
                        .trim_end()
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        ["install", source] => {
            if !Path::new(source).is_dir() {
                return Err("Git installs require --rev <commit|tag>".into());
            }
            let id = store.install(source, None)?;
            let _ = request("plugins-refresh", Vec::new());
            Ok(format!("installed {id} (disabled)"))
        }
        ["install", source, "--rev", revision] => {
            let configured = Config::default_path().and_then(|path| {
                Config::load_layered(&path, Config::settings_path().ok().as_deref())
            })?;
            let offline = request("inspect", Vec::new())
                .ok()
                .and_then(|reply| reply.data)
                .and_then(|data| data["offline_mode"].as_bool())
                .unwrap_or(configured.network.offline_mode);
            if offline && !source.starts_with("file://") {
                return Err("offline mode blocks remote installs".into());
            }
            let id = store.install(source, Some(revision))?;
            let _ = request("plugins-refresh", Vec::new());
            Ok(format!("installed {id} (disabled)"))
        }
        [verb @ ("enable" | "disable" | "remove"), id] => {
            if *verb == "remove" {
                store.remove(id)?;
            } else {
                store.set_enabled(id, *verb == "enable", None)?;
            }
            let _ = request("plugins-refresh", Vec::new());
            Ok(format!("{verb} {id}"))
        }
        ["enable", id, "--grant", raw] => {
            let grants = raw
                .split(',')
                .map(|name| {
                    Permission::parse(name).ok_or_else(|| format!("unknown permission {name:?}"))
                })
                .collect::<Result<_, _>>()?;
            store.set_enabled(id, true, Some(grants))?;
            let _ = request("plugins-refresh", Vec::new());
            Ok(format!("enabled {id}"))
        }
        ["reload", id] => Ok(request("plugins-reload", vec![(*id).into()])?.message),
        _ => Err(USAGE.into()),
    }
}
