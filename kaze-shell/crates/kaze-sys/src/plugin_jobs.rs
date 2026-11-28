use calloop::channel::Sender;
use kaze_core::SystemEvent;
use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::Duration;
use tokio::{io::AsyncReadExt, process::Command, task::JoinHandle};

#[derive(Debug)]
pub enum PluginJob {
    Exec(String, Vec<String>),
    Http(String),
}

#[derive(Default)]
pub(crate) struct Jobs(BTreeMap<String, JoinHandle<()>>);

impl Jobs {
    pub fn submit(&mut self, sender: Sender<SystemEvent>, id: String, ticket: u64, job: PluginJob) {
        self.0.retain(|_, task| !task.is_finished());
        if self.0.contains_key(&id) || self.0.len() >= 4 {
            return;
        }
        let action = match &job {
            PluginJob::Exec(..) => "exec",
            PluginJob::Http(_) => "http",
        };
        let key = id.clone();
        let handle = tokio::spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(4), execute(job)).await;
            let response = match result {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => format!("error: {error}"),
                Err(_) => "error: request timed out".into(),
            };
            let _ = sender.send(SystemEvent::PluginJobDone {
                id,
                ticket,
                action: action.into(),
                response,
            });
        });
        self.0.insert(key, handle);
    }

    pub fn cancel(&mut self, id: Option<&str>) {
        if let Some(id) = id {
            if let Some(task) = self.0.remove(id) {
                task.abort();
            }
        } else {
            for task in std::mem::take(&mut self.0).into_values() {
                task.abort();
            }
        }
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.cancel(None);
    }
}

async fn execute(job: PluginJob) -> Result<String, String> {
    const LIMIT: u64 = 16 * 1024;
    let mut cmd = match job {
        PluginJob::Http(url) => {
            let mut cmd = Command::new("curl");
            cmd.args([
                "-q",
                "--fail",
                "--silent",
                "--proto",
                "=https,http",
                "--max-time",
                "3",
                "--max-filesize",
                "16384",
                "--globoff",
                "--",
                &url,
            ]);
            cmd
        }
        PluginJob::Exec(program, args) => {
            let mut cmd = Command::new(program);
            cmd.args(args);
            cmd
        }
    };
    let mut process = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| err.to_string())?;
    let output = process.stdout.take().ok_or("no child stdout")?;
    let mut body = Vec::new();
    output
        .take(LIMIT + 1)
        .read_to_end(&mut body)
        .await
        .map_err(|err| err.to_string())?;
    if body.len() as u64 > LIMIT {
        return Err("plugin job produced too much data".into());
    }
    let status = process.wait().await.map_err(|err| err.to_string())?;
    if !status.success() {
        return Err(format!("plugin job failed: {status}"));
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
