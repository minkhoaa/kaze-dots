use calloop::channel::Sender;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{self, SyncSender};
use std::time::Duration;
use zeroize::Zeroizing;

const MAX_FRAME: usize = 64 * 1024;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request<'a> {
    CreateSession {
        username: &'a str,
    },
    PostAuthMessageResponse {
        response: Option<&'a str>,
    },
    StartSession {
        cmd: &'a [String],
        env: [&'a str; 0],
    },
    CancelSession,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    Success,
    AuthMessage {
        auth_message_type: AuthType,
        auth_message: String,
    },
    Error {
        error_type: String,
        description: String,
    },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AuthType {
    Visible,
    Secret,
    Info,
    Error,
}

pub(crate) enum Command {
    Begin(String),
    Reply(Option<Zeroizing<String>>),
    Start(Vec<String>),
    Cancel,
}

pub(crate) enum Event {
    Prompt(AuthType, String),
    Authenticated,
    Rejected(String),
    Failed(String),
    Started,
}

fn exchange(stream: &mut UnixStream, request: Request<'_>) -> Result<Response, String> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(8 * 1024));
    serde_json::to_writer(&mut *bytes, &request).map_err(|err| err.to_string())?;
    if bytes.len() > MAX_FRAME {
        return Err("oversized greetd request".into());
    }
    stream
        .write_all(&(bytes.len() as u32).to_ne_bytes())
        .and_then(|()| stream.write_all(&bytes))
        .map_err(|err| format!("greetd write: {err}"))?;
    drop(bytes);
    let mut len = [0; 4];
    stream
        .read_exact(&mut len)
        .map_err(|err| format!("greetd frame: {err}"))?;
    let len = u32::from_ne_bytes(len) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err("invalid greetd frame length".into());
    }
    let mut body = vec![0; len];
    stream
        .read_exact(&mut body)
        .map_err(|err| format!("greetd response: {err}"))?;
    serde_json::from_slice(&body).map_err(|err| format!("invalid greetd response: {err}"))
}

pub(crate) fn start(path: &Path, events: Sender<Event>) -> Result<SyncSender<Command>, String> {
    if !path.is_absolute() {
        return Err("GREETD_SOCK must be absolute".into());
    }
    let stream = UnixStream::connect(path).map_err(|err| format!("GREETD_SOCK: {err}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(2))))
        .map_err(|err| err.to_string())?;
    let (tx, rx) = mpsc::sync_channel(4);
    std::thread::Builder::new()
        .name("kaze-greetd-ipc".into())
        .spawn(move || {
            let mut stream = stream;
            let mut active = false;
            let mut prompts = 0;
            for command in rx {
                let start = matches!(command, Command::Start(_));
                let response = match &command {
                    Command::Begin(username) => {
                        if active {
                            if let Err(error) = exchange(&mut stream, Request::CancelSession) {
                                let _ = events.send(Event::Failed(error));
                                return;
                            }
                        }
                        active = true;
                        prompts = 0;
                        exchange(&mut stream, Request::CreateSession { username })
                    }
                    Command::Reply(value) if active => exchange(
                        &mut stream,
                        Request::PostAuthMessageResponse {
                            response: value.as_ref().map(|value| value.as_str()),
                        },
                    ),
                    Command::Start(cmd) if active => {
                        exchange(&mut stream, Request::StartSession { cmd, env: [] })
                    }
                    Command::Cancel => break,
                    _ => continue,
                };
                // Drop and zeroize any password before notifying the UI.
                drop(command);
                let event = match response {
                    Ok(Response::Success) if start => {
                        let _ = events.send(Event::Started);
                        return;
                    }
                    Ok(Response::Success) => Event::Authenticated,
                    Ok(Response::AuthMessage {
                        auth_message_type,
                        auth_message,
                    }) => {
                        prompts += 1;
                        if prompts > 64 {
                            let _ = exchange(&mut stream, Request::CancelSession);
                            active = false;
                            Event::Rejected("greetd sent too many prompts".into())
                        } else {
                            Event::Prompt(
                                auth_message_type,
                                auth_message
                                    .chars()
                                    .filter(|ch| !ch.is_control())
                                    .take(384)
                                    .collect(),
                            )
                        }
                    }
                    Ok(Response::Error {
                        error_type,
                        description,
                    }) => {
                        if active {
                            let _ = exchange(&mut stream, Request::CancelSession);
                        }
                        active = false;
                        let desc = description
                            .chars()
                            .filter(|ch| !ch.is_control())
                            .take(384)
                            .collect();
                        if error_type == "auth_error" {
                            Event::Rejected(desc)
                        } else {
                            Event::Failed(desc)
                        }
                    }
                    Err(error) => {
                        let _ = events.send(Event::Failed(error));
                        return;
                    }
                };
                if events.send(event).is_err() {
                    break;
                }
            }
            if active {
                let _ = exchange(&mut stream, Request::CancelSession);
            }
        })
        .map_err(|err| err.to_string())?;
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_endian_wire_and_bounds() {
        let (mut client, mut server) = UnixStream::pair().expect("private pair");
        let peer = std::thread::spawn(move || {
            let mut len = [0; 4];
            server.read_exact(&mut len).expect("native header");
            let mut bytes = vec![0; u32::from_ne_bytes(len) as usize];
            server.read_exact(&mut bytes).expect("body");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).expect("valid JSON"),
                serde_json::json!({"type":"create_session", "username":"bench"})
            );
            server
                .write_all(&u32::MAX.to_ne_bytes())
                .expect("invalid response header");
        });
        assert_eq!(
            exchange(&mut client, Request::CreateSession { username: "bench" })
                .expect_err("bounded read"),
            "invalid greetd frame length"
        );
        peer.join().expect("mock peer");
    }
}
