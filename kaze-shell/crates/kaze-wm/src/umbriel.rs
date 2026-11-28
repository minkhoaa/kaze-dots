use super::{wire, Capabilities, CompositorBackend, EventStream, Kind, Update, WmAction};
use kaze_core::WorkspaceState;
use serde_json::{json, Value};
use std::io::{self, BufReader, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub(crate) struct Umbriel(pub PathBuf);

impl CompositorBackend for Umbriel {
    fn kind(&self) -> Kind {
        Kind::Umbriel
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            overview_events: true,
            session_exit: true,
            ..Default::default()
        }
    }

    fn connect(&self) -> Result<Option<Box<dyn EventStream>>, String> {
        // Workspaces and windows are already provided by the Wayland globals.
        let mut stream = wire::connect(&self.0).map_err(|err| err.to_string())?;
        stream
            .write_all(b"{\"cmd\":\"subscribe\",\"events\":[\"overview\",\"keyboard_layout\"]}\n")
            .map_err(|err| err.to_string())?;
        let mut reader = BufReader::new(stream);
        let initial: Value = wire::read_json_line(&mut reader)?;
        if initial["event"] != "overview" || initial["data"]["open"].as_bool().is_none() {
            return Err("Umbriel did not acknowledge the overview subscription".into());
        }
        let pending = reader.buffer().to_vec();
        let stream = reader.into_inner();
        stream
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        Ok(Some(Box::new(Stream {
            stream,
            pending,
            initial: parse_event(&initial),
        })))
    }

    fn perform(&self, action: &WmAction, _: &[WorkspaceState]) -> Result<bool, String> {
        if *action != WmAction::Exit {
            return Ok(false);
        }
        let mut stream = wire::connect(&self.0).map_err(|err| err.to_string())?;
        let request = json!({"cmd":"action", "action":"session-quit", "skip_confirmation":true});
        writeln!(&mut stream, "{request}").map_err(|err| err.to_string())?;
        let response: Value = wire::read_json_line(&mut BufReader::new(stream))?;
        if response.get("ok").is_some() {
            Ok(true)
        } else {
            Err("Umbriel refused session-quit".into())
        }
    }
}

struct Stream {
    stream: UnixStream,
    pending: Vec<u8>,
    initial: Option<Update>,
}

impl AsFd for Stream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

impl EventStream for Stream {
    fn read_events(&mut self) -> io::Result<Option<Vec<Update>>> {
        let eof = wire::receive(&mut self.stream, &mut self.pending)?;
        let mut events: Vec<_> = self.initial.take().into_iter().collect();
        if let Some(last) = self.pending.iter().rposition(|byte| *byte == b'\n') {
            events.extend(
                self.pending[..last]
                    .split(|byte| *byte == b'\n')
                    .filter_map(|line| parse_event(&serde_json::from_slice(line).ok()?)),
            );
            self.pending.drain(..=last);
        }
        Ok((!eof || !events.is_empty()).then_some(events))
    }
}

fn parse_event(event: &Value) -> Option<Update> {
    let data = &event["data"];
    match event["event"].as_str()? {
        "overview" => Some(Update::Overview(data["open"].as_bool()?)),
        "keyboard_layout" => {
            let index = usize::try_from(data["current_index"].as_u64()?).ok()?;
            Some(Update::KeyboardLayout(
                data["names"].get(index)?.as_str()?.into(),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_keeps_fragments_and_reports_hangup() -> io::Result<()> {
        let (client, mut server) = UnixStream::pair()?;
        client.set_nonblocking(true)?;
        let mut stream = Stream {
            stream: client,
            pending: Vec::new(),
            initial: None,
        };
        server.write_all(b"{\"event\":\"overview\",\"data\":{")?;
        assert!(stream
            .read_events()?
            .is_some_and(|events| events.is_empty()));
        server.write_all(b"\"open\":true}}\n{\"event\":\"keyboard_layout\",\"data\":{\"names\":[\"English\",\"Vietnamese\"],\"current_index\":1}}\n")?;
        assert!(
            matches!(stream.read_events()?.as_deref(), Some([Update::Overview(true), Update::KeyboardLayout(layout)]) if layout == "Vietnamese")
        );
        drop(server);
        assert!(stream.read_events()?.is_none());
        Ok(())
    }
}
