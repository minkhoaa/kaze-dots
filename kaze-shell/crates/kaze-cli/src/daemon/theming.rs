use super::Daemon;
use calloop::channel::Sender;
use kaze_core::config::FirefoxThemeConfig;
use kaze_core::{ResolvedPalette, ThemeMode};
use kaze_ext_theming::{firefox, TemplateEngine, TemplateStatus};
use kaze_ipc::{IpcResponder, IpcResponse};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

enum Operation {
    Apply {
        palette: Box<ResolvedPalette>,
        mode: ThemeMode,
        enabled: Vec<String>,
    },
    Undo(String),
}

struct Job {
    operation: Operation,
    responder: Option<IpcResponder>,
}

pub(super) struct ThemeResult {
    statuses: Result<Vec<TemplateStatus>, String>,
}

#[derive(Default)]
pub(super) struct ThemeJobs {
    in_flight: bool,
    queued: VecDeque<Job>,
    status: BTreeMap<String, TemplateStatus>,
    firefox_manifest: Option<FirefoxThemeConfig>,
}

impl ThemeJobs {
    pub(super) fn statuses(&self) -> Vec<&TemplateStatus> {
        self.status.values().collect()
    }
}

impl Daemon {
    pub(super) fn apply_templates(&mut self) -> Result<String, String> {
        self.queue_template_apply(None)
    }

    pub(super) fn queue_template_apply(
        &mut self,
        responder: Option<IpcResponder>,
    ) -> Result<String, String> {
        self.update_firefox();
        // Hyprland applies colors directly. Generating files and running hooks can block
        // and is serialized separately so the compositor and UI stay responsive.
        let enabled = self.state.config.theming.templates.clone();
        if enabled.iter().any(|id| id == "hyprland") {
            let colors = self.state.palette.for_mode(self.state.theme_mode);
            let (_, active, inactive, lua) = kaze_core::theme::render_hyprland_lua(colors);
            self.push_live_hypr_colors(&active, &inactive, &lua);
        }
        let name = self.state.palette.name.clone();
        let job = Job {
            operation: Operation::Apply {
                palette: Box::new(self.state.palette.clone()),
                mode: self.state.theme_mode,
                enabled,
            },
            responder,
        };
        self.enqueue_template_job(job)?;
        Ok(format!(
            "queued {name} ({})",
            self.state.theme_mode.as_str()
        ))
    }

    pub(super) fn queue_template_undo(&mut self, id: String, responder: IpcResponder) {
        let _ = self.enqueue_template_job(Job {
            operation: Operation::Undo(id),
            responder: Some(responder),
        });
    }

    fn enqueue_template_job(&mut self, job: Job) -> Result<(), String> {
        if self.theme_jobs.queued.len() >= 16 {
            let message = "theme operation queue is full";
            if let Some(responder) = job.responder {
                responder.send(&IpcResponse::err(message));
            }
            return Err(message.into());
        }
        if job.responder.is_none()
            && self
                .theme_jobs
                .queued
                .back()
                .is_some_and(|prev| prev.responder.is_none())
        {
            self.theme_jobs.queued.pop_back();
        }
        self.theme_jobs.queued.push_back(job);
        self.start_theme_job();
        Ok(())
    }

    fn start_theme_job(&mut self) {
        if self.theme_jobs.in_flight {
            return;
        }
        let Some(mut job) = self.theme_jobs.queued.pop_front() else {
            return;
        };
        // Retain the responder until spawn succeeds so failures can be reported via IPC.
        self.theme_responder = job.responder.take();
        let sender = self.theme_tx.clone();
        match std::thread::Builder::new()
            .name("kaze-theming".into())
            .spawn(move || run_theme_job(job.operation, sender))
        {
            Ok(_) => self.theme_jobs.in_flight = true,
            Err(err) => self.accept_theme_result(ThemeResult {
                statuses: Err(format!("could not start template worker: {err}")),
            }),
        }
    }

    pub(super) fn accept_theme_result(&mut self, result: ThemeResult) {
        self.theme_jobs.in_flight = false;
        let responder = self.theme_responder.take();
        let response = match result.statuses {
            Ok(statuses) => {
                let mut failures = Vec::new();
                for status in &statuses {
                    if !status.ok {
                        failures.push(format!("{}: {}", status.id, status.message));
                    }
                    self.theme_jobs
                        .status
                        .insert(status.id.clone(), status.clone());
                }
                if failures.is_empty() {
                    IpcResponse::ok_data("theme templates updated", serde_json::json!(statuses))
                } else {
                    IpcResponse::err(failures.join("; "))
                }
            }
            Err(err) => IpcResponse::err(err),
        };
        if let Some(responder) = responder {
            responder.send(&response);
        } else if !response.ok {
            eprintln!("kaze-shell: {}", response.message);
        }
        if self.ui.has_settings_window() {
            self.sync_settings_status(None);
        }
        self.start_theme_job();
    }

    fn update_firefox(&mut self) {
        let config = &self.state.config.theming.firefox;
        if self.theme_jobs.firefox_manifest.as_ref() != Some(config) {
            let result = std::env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or_else(|| "HOME is not set".to_string())
                .and_then(|home| {
                    let executable = std::env::current_exe()
                        .map_err(|err| format!("could not find kaze-shell binary: {err}"))?;
                    if config.enabled {
                        firefox::install_manifest(&home, &executable, &config.extension_id)
                    } else if self
                        .theme_jobs
                        .firefox_manifest
                        .as_ref()
                        .is_some_and(|old| old.enabled)
                    {
                        firefox::remove_manifest(&home, &executable)
                    } else {
                        Ok(())
                    }
                });
            if let Err(err) = result {
                eprintln!("kaze-shell: Firefox manifest: {err}");
            } else {
                self.theme_jobs.firefox_manifest = Some(config.clone());
            }
        }
        if config.enabled {
            let colors = self.state.palette.for_mode(self.state.theme_mode);
            if let Err(err) = firefox::publish_palette(colors) {
                eprintln!("kaze-shell: Firefox theme: {err}");
            }
        }
    }
}

fn run_theme_job(operation: Operation, sender: Sender<ThemeResult>) {
    let statuses = TemplateEngine::from_env().map(|mut engine| match operation {
        Operation::Apply {
            palette,
            mode,
            enabled,
        } => engine.apply(&palette, mode, &enabled),
        Operation::Undo(id) => vec![engine.undo(&id)],
    });
    let _ = sender.send(ThemeResult { statuses });
}
