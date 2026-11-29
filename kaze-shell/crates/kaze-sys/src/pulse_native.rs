use calloop::channel::Sender as CalloopSender;
use kaze_core::{AudioDeviceInfo, AudioState, AudioStreamInfo, OsdKind, SystemEvent};
use std::collections::HashMap;
use std::env;
use std::f32::consts::PI;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use crate::pipewire_privacy::PrivacyUpdate;
mod spectrum;
use spectrum::SpectrumMonitor;

// PulseAudio Native Protocol command opcodes (verified against PipeWire module-protocol-pulse/commands.h).
const PA_COMMAND_ERROR: u32 = 0;
const PA_COMMAND_REPLY: u32 = 2;
const PA_COMMAND_AUTH: u32 = 8;
const PA_COMMAND_SET_CLIENT_NAME: u32 = 9;
const PA_COMMAND_GET_SERVER_INFO: u32 = 20;
const PA_COMMAND_GET_SINK_INFO: u32 = 21;
const PA_COMMAND_GET_SINK_INFO_LIST: u32 = 22;
const PA_COMMAND_GET_SOURCE_INFO: u32 = 23;
const PA_COMMAND_GET_SOURCE_INFO_LIST: u32 = 24;
const PA_COMMAND_GET_SINK_INPUT_INFO_LIST: u32 = 30;
const PA_COMMAND_GET_SOURCE_OUTPUT_INFO_LIST: u32 = 32;
const PA_COMMAND_SUBSCRIBE: u32 = 35;
const PA_COMMAND_SET_SINK_VOLUME: u32 = 36;
const PA_COMMAND_SET_SINK_INPUT_VOLUME: u32 = 37;
const PA_COMMAND_SET_SINK_MUTE: u32 = 39;
const PA_COMMAND_SET_SOURCE_MUTE: u32 = 40;
const PA_COMMAND_SET_DEFAULT_SINK: u32 = 44;
const PA_COMMAND_SET_DEFAULT_SOURCE: u32 = 45;
const PA_COMMAND_SUBSCRIBE_EVENT: u32 = 66;
const PA_COMMAND_SET_SINK_INPUT_MUTE: u32 = 69;

const PA_SUBSCRIPTION_MASK_SINK: u32 = 0x0001;
const PA_SUBSCRIPTION_MASK_SOURCE: u32 = 0x0002;
const PA_SUBSCRIPTION_MASK_SINK_INPUT: u32 = 0x0004;
const PA_SUBSCRIPTION_MASK_SOURCE_OUTPUT: u32 = 0x0008;
const PA_SUBSCRIPTION_MASK_SERVER: u32 = 0x0080;

const PA_ERR_NOENTITY: u32 = 5;
const PA_ERR_CONNECTIONTERMINATED: u32 = 11;
const PA_INVALID_INDEX: u32 = 0xFFFF_FFFF;
const PA_VOLUME_NORM: u32 = 0x0001_0000; // 65536 = 100%
const PA_VOLUME_MAX_PCT: u8 = 150;
const PA_PROTOCOL_VERSION: u32 = 35;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

const TAG_STRING: u8 = b't';
const TAG_STRING_NULL: u8 = b'N';
const TAG_U32: u8 = b'L';
const TAG_U8: u8 = b'B';
const TAG_U64: u8 = b'R';
const TAG_S64: u8 = b'r';
const TAG_SAMPLE_SPEC: u8 = b'a';
const TAG_ARBITRARY: u8 = b'x';
const TAG_BOOLEAN_TRUE: u8 = b'1';
const TAG_BOOLEAN_FALSE: u8 = b'0';
const TAG_TIMEVAL: u8 = b'T';
const TAG_USEC: u8 = b'U';
const TAG_CHANNEL_MAP: u8 = b'm';
const TAG_CVOLUME: u8 = b'v';
const TAG_PROPLIST: u8 = b'P';
const TAG_VOLUME: u8 = b'V';
const TAG_FORMAT_INFO: u8 = b'f';

#[derive(Debug, Clone)]
pub enum AudioCmd {
    StepVolume(i32),
    SetVolume(u8),
    ToggleMute,
    ToggleMicMute,
    SetDefaultSink(String),
    SetDefaultSource(String),
    SetStreamVolume { index: u32, pct: u8 },
    SetStreamMute { index: u32, muted: bool },
    SocketChanged { core: bool },
    SetSpectrumSubscribers { count: usize, fps: u32 },
    SpectrumNativePlayback(bool),
}

#[derive(Default)]
struct TagWriter {
    buf: Vec<u8>,
}

impl TagWriter {
    fn put_u32(&mut self, v: u32) {
        self.buf.push(TAG_U32);
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn put_sample_spec(&mut self, format: u8, channels: u8, rate: u32) {
        self.buf.push(TAG_SAMPLE_SPEC);
        self.buf.push(format);
        self.buf.push(channels);
        self.buf.extend_from_slice(&rate.to_be_bytes());
    }

    fn put_channel_map(&mut self, map: &[u8]) {
        self.buf.push(TAG_CHANNEL_MAP);
        self.buf.push(map.len() as u8);
        self.buf.extend_from_slice(map);
    }

    fn put_u8(&mut self, value: u8) {
        self.buf.extend_from_slice(&[TAG_U8, value]);
    }

    #[cfg(test)]
    fn put_null_string(&mut self) {
        self.buf.push(TAG_STRING_NULL);
    }

    fn put_bool(&mut self, v: bool) {
        self.buf.push(if v {
            TAG_BOOLEAN_TRUE
        } else {
            TAG_BOOLEAN_FALSE
        });
    }

    fn put_string(&mut self, s: &str) {
        self.buf.push(TAG_STRING);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    fn put_arbitrary(&mut self, bytes: &[u8]) {
        self.buf.push(TAG_ARBITRARY);
        self.buf
            .extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(bytes);
    }

    fn put_cvolume(&mut self, channels: &[u32]) {
        self.buf.push(TAG_CVOLUME);
        self.buf.push(channels.len().min(32) as u8);
        for &v in channels.iter().take(32) {
            self.buf.extend_from_slice(&v.to_be_bytes());
        }
    }

    fn put_proplist(&mut self, pairs: &[(&str, &str)]) {
        self.buf.push(TAG_PROPLIST);
        for (k, v) in pairs {
            let mut val_bytes = v.as_bytes().to_vec();
            val_bytes.push(0);
            self.put_string(k);
            self.put_u32(val_bytes.len() as u32);
            self.put_arbitrary(&val_bytes);
        }
        self.buf.push(TAG_STRING_NULL);
    }

    fn finish(self) -> Vec<u8> {
        self.buf
    }
}

struct TagReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> TagReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_byte(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn read_exact(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn read_u32_raw(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.read_exact(4)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    }

    fn read_u32(&mut self) -> Option<u32> {
        if self.read_byte()? != TAG_U32 {
            return None;
        }
        self.read_u32_raw()
    }

    fn read_string(&mut self) -> Option<Option<String>> {
        match self.read_byte()? {
            TAG_STRING_NULL => Some(None),
            TAG_STRING => {
                let rem = self.data.get(self.pos..)?;
                let nul = rem.iter().position(|&b| b == 0)?;
                let s = String::from_utf8_lossy(&rem[..nul]).into_owned();
                self.pos += nul + 1;
                Some(Some(s))
            }
            _ => None,
        }
    }

    fn read_bool(&mut self) -> Option<bool> {
        match self.read_byte()? {
            TAG_BOOLEAN_TRUE => Some(true),
            TAG_BOOLEAN_FALSE => Some(false),
            _ => None,
        }
    }

    fn read_cvolume(&mut self) -> Option<Vec<u32>> {
        if self.read_byte()? != TAG_CVOLUME {
            return None;
        }
        let n = usize::from(self.read_byte()?);
        let mut vols = Vec::with_capacity(n);
        for _ in 0..n {
            vols.push(self.read_u32_raw()?);
        }
        Some(vols)
    }

    fn skip_sample_spec(&mut self) -> Option<()> {
        if self.read_byte()? != TAG_SAMPLE_SPEC {
            return None;
        }
        self.read_exact(6)?; // format(1) + channels(1) + rate(4)
        Some(())
    }

    fn skip_channel_map(&mut self) -> Option<()> {
        if self.read_byte()? != TAG_CHANNEL_MAP {
            return None;
        }
        let n = usize::from(self.read_byte()?);
        self.read_exact(n)?;
        Some(())
    }

    fn read_proplist(&mut self) -> Option<HashMap<String, String>> {
        if self.read_byte()? != TAG_PROPLIST {
            return None;
        }
        let mut map = HashMap::new();
        loop {
            let key = self.read_string()?;
            let Some(k) = key else {
                break;
            };
            let _len = self.read_u32()?;
            if self.read_byte()? == TAG_ARBITRARY {
                let raw_len = self.read_u32_raw()? as usize;
                let raw = self.read_exact(raw_len)?;
                let nul = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                map.insert(k, String::from_utf8_lossy(&raw[..nul]).into_owned());
            } else {
                self.pos = self.pos.saturating_sub(1);
                self.skip_any()?;
            }
        }
        Some(map)
    }

    fn read_u8_val(&mut self) -> Option<u8> {
        if self.read_byte()? != TAG_U8 {
            return None;
        }
        self.read_byte()
    }

    fn read_usec(&mut self) -> Option<u64> {
        if self.read_byte()? != TAG_USEC {
            return None;
        }
        let b: [u8; 8] = self.read_exact(8)?.try_into().ok()?;
        Some(u64::from_be_bytes(b))
    }

    fn read_volume_single(&mut self) -> Option<u32> {
        if self.read_byte()? != TAG_VOLUME {
            return None;
        }
        self.read_u32_raw()
    }

    #[allow(dead_code)]
    fn skip_any(&mut self) -> Option<()> {
        let tag = self.read_byte()?;
        match tag {
            TAG_STRING_NULL | TAG_BOOLEAN_TRUE | TAG_BOOLEAN_FALSE => Some(()),
            TAG_STRING => {
                let rem = self.data.get(self.pos..)?;
                let nul = rem.iter().position(|&b| b == 0)?;
                self.pos += nul + 1;
                Some(())
            }
            TAG_U8 => {
                self.read_exact(1)?;
                Some(())
            }
            TAG_U32 | TAG_VOLUME => {
                self.read_exact(4)?;
                Some(())
            }
            TAG_U64 | TAG_S64 | TAG_USEC | TAG_TIMEVAL => {
                self.read_exact(8)?;
                Some(())
            }
            TAG_SAMPLE_SPEC => {
                self.read_exact(6)?;
                Some(())
            }
            TAG_CHANNEL_MAP => {
                let n = usize::from(self.read_byte()?);
                self.read_exact(n)?;
                Some(())
            }
            TAG_CVOLUME => {
                let n = usize::from(self.read_byte()?);
                self.read_exact(n * 4)?;
                Some(())
            }
            TAG_ARBITRARY => {
                let n = self.read_u32_raw()? as usize;
                self.read_exact(n)?;
                Some(())
            }
            TAG_PROPLIST => {
                loop {
                    let key = self.read_string()?;
                    if key.is_none() {
                        break;
                    }
                    let _len = self.read_u32()?;
                    self.skip_any()?;
                }
                Some(())
            }
            TAG_FORMAT_INFO => {
                self.skip_any()?; // encoding
                self.skip_any()?; // proplist
                Some(())
            }
            _ => None,
        }
    }
}

pub fn volume_to_pct(cvolume: &[u32]) -> u8 {
    if cvolume.is_empty() {
        return 0;
    }
    let max_vol = cvolume.iter().copied().max().unwrap_or(0);
    let pct = ((f64::from(max_vol) / f64::from(PA_VOLUME_NORM)) * 100.0).round();
    pct.clamp(0.0, f64::from(PA_VOLUME_MAX_PCT)) as u8
}

pub fn pct_to_pa_volume(pct: u8) -> u32 {
    let clamped = pct.min(PA_VOLUME_MAX_PCT);
    ((f64::from(clamped) / 100.0) * f64::from(PA_VOLUME_NORM)).round() as u32
}

struct PulseConn {
    stream: UnixStream,
    next_tag: u32,
    received: Vec<u8>,
    state_changed: bool,
}

impl PulseConn {
    fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            next_tag: 1,
            received: Vec::with_capacity(4096),
            state_changed: false,
        }
    }

    async fn connect_at(sock: &Path) -> io::Result<Self> {
        let mut conn = Self::new(UnixStream::connect(sock).await?);
        conn.handshake().await?;
        Ok(conn)
    }

    fn alloc_tag(&mut self) -> u32 {
        let t = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1).max(1);
        t
    }

    async fn send_packet(&mut self, payload: &[u8]) -> io::Result<()> {
        let mut header = [0u8; 20];
        header[0..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        header[4..8].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
        self.stream.write_all(&header).await?;
        self.stream.write_all(payload).await?;
        self.stream.flush().await
    }

    async fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.read_frame(4 * 1024 * 1024).await.map(|(_, body)| body)
    }

    async fn read_frame(&mut self, max_len: usize) -> io::Result<(u32, Vec<u8>)> {
        loop {
            if self.received.len() >= 20 {
                let len = u32::from_be_bytes(self.received[..4].try_into().expect("length field"))
                    as usize;
                if len > max_len {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "pulse packet exceeds safety limit",
                    ));
                }
                if self.received.len() >= 20 + len {
                    let channel =
                        u32::from_be_bytes(self.received[4..8].try_into().expect("channel field"));
                    let payload = self.received[20..20 + len].to_vec();
                    self.received.drain(..20 + len);
                    return Ok((channel, payload));
                }
            }
            // A control command can win select! between the header and payload.
            // Keep the partial frame on the connection, not in the cancelled future.
            if self.stream.read_buf(&mut self.received).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    /// Preserves interleaved subscription events while waiting for a tagged reply.
    async fn call(
        &mut self,
        cmd: u32,
        build_body: impl FnOnce(&mut TagWriter),
    ) -> io::Result<Vec<u8>> {
        let tag = self.alloc_tag();
        let mut w = TagWriter::default();
        w.put_u32(cmd);
        w.put_u32(tag);
        build_body(&mut w);
        self.send_packet(&w.finish()).await?;

        // A burst of subscription frames must not exhaust a reply's budget.
        // Callers bound the request by time, not by the number of unrelated frames.
        loop {
            let pkt = self.read_packet().await?;
            let mut r = TagReader::new(&pkt);
            let Some(opcode) = r.read_u32() else {
                continue;
            };
            let Some(reply_tag) = r.read_u32() else {
                continue;
            };
            if opcode == PA_COMMAND_SUBSCRIBE_EVENT {
                self.state_changed = true;
                continue;
            }
            if reply_tag == tag {
                if opcode == PA_COMMAND_ERROR {
                    let err_code = r.read_u32().unwrap_or(0);
                    let kind = match err_code {
                        PA_ERR_NOENTITY => io::ErrorKind::NotFound,
                        PA_ERR_CONNECTIONTERMINATED => io::ErrorKind::ConnectionAborted,
                        _ => io::ErrorKind::Other,
                    };
                    return Err(io::Error::new(
                        kind,
                        format!("pulse command {cmd} returned error code {err_code}"),
                    ));
                }
                if opcode == PA_COMMAND_REPLY {
                    return Ok(pkt[r.pos..].to_vec());
                }
            }
        }
    }

    async fn handshake(&mut self) -> io::Result<()> {
        let cookie = read_pulse_cookie();
        let _ = self
            .call(PA_COMMAND_AUTH, |w| {
                w.put_u32(PA_PROTOCOL_VERSION);
                w.put_arbitrary(&cookie);
            })
            .await?;

        let _ = self
            .call(PA_COMMAND_SET_CLIENT_NAME, |w| {
                w.put_proplist(&[("application.name", "kaze-shell")]);
            })
            .await?;

        let mask = PA_SUBSCRIPTION_MASK_SINK
            | PA_SUBSCRIPTION_MASK_SOURCE
            | PA_SUBSCRIPTION_MASK_SINK_INPUT
            | PA_SUBSCRIPTION_MASK_SOURCE_OUTPUT
            | PA_SUBSCRIPTION_MASK_SERVER;
        let _ = self
            .call(PA_COMMAND_SUBSCRIBE, |w| {
                w.put_u32(mask);
            })
            .await?;

        Ok(())
    }

    async fn list(&mut self, cmd: u32) -> io::Result<Vec<u8>> {
        Ok(allow_missing(self.call(cmd, |_| {}).await)?.unwrap_or_default())
    }

    async fn set_default_sink(&mut self, name: &str) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_DEFAULT_SINK, |w| {
                w.put_string(name);
            })
            .await?;
        Ok(())
    }

    async fn set_default_source(&mut self, name: &str) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_DEFAULT_SOURCE, |w| {
                w.put_string(name);
            })
            .await?;
        Ok(())
    }

    async fn set_sink_input_volume(&mut self, index: u32, pct: u8) -> io::Result<()> {
        let cvol = vec![pct_to_pa_volume(pct); 2];
        let _ = self
            .call(PA_COMMAND_SET_SINK_INPUT_VOLUME, |w| {
                w.put_u32(index);
                w.put_cvolume(&cvol);
            })
            .await?;
        Ok(())
    }

    async fn set_sink_input_mute(&mut self, index: u32, muted: bool) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_SINK_INPUT_MUTE, |w| {
                w.put_u32(index);
                w.put_bool(muted);
            })
            .await?;
        Ok(())
    }

    async fn get_server_defaults(&mut self) -> io::Result<(String, String)> {
        let body = self.call(PA_COMMAND_GET_SERVER_INFO, |_| {}).await?;
        parse_server_info(&body)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid server info"))
    }

    async fn get_sink_info(
        &mut self,
        sink_name: &str,
    ) -> io::Result<(u32, String, Vec<u32>, bool)> {
        let body = self
            .call(PA_COMMAND_GET_SINK_INFO, |w| {
                w.put_u32(PA_INVALID_INDEX);
                w.put_string(sink_name);
            })
            .await?;
        parse_device_volume_mute(&body)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid sink info"))
    }

    async fn get_source_info(
        &mut self,
        source_name: &str,
    ) -> io::Result<(u32, String, Vec<u32>, bool)> {
        let body = self
            .call(PA_COMMAND_GET_SOURCE_INFO, |w| {
                w.put_u32(PA_INVALID_INDEX);
                w.put_string(source_name);
            })
            .await?;
        parse_device_volume_mute(&body)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid source info"))
    }

    async fn set_sink_volume(&mut self, sink_name: &str, cvolume: &[u32]) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_SINK_VOLUME, |w| {
                w.put_u32(PA_INVALID_INDEX);
                w.put_string(sink_name);
                w.put_cvolume(cvolume);
            })
            .await?;
        Ok(())
    }

    async fn set_sink_mute(&mut self, sink_name: &str, mute: bool) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_SINK_MUTE, |w| {
                w.put_u32(PA_INVALID_INDEX);
                w.put_string(sink_name);
                w.put_bool(mute);
            })
            .await?;
        Ok(())
    }

    async fn set_source_mute(&mut self, source_name: &str, mute: bool) -> io::Result<()> {
        let _ = self
            .call(PA_COMMAND_SET_SOURCE_MUTE, |w| {
                w.put_u32(PA_INVALID_INDEX);
                w.put_string(source_name);
                w.put_bool(mute);
            })
            .await?;
        Ok(())
    }

    async fn fetch_state(
        &mut self,
        mut on_sink: impl FnMut(&str, u8, bool),
    ) -> io::Result<(AudioState, usize, Vec<String>)> {
        let (default_sink, source_name) = self.get_server_defaults().await?;
        let mut sink = if default_sink.is_empty() {
            None
        } else {
            allow_missing(self.get_sink_info(&default_sink).await)?
        };
        // A graph restart can leave the advertised default pointing at an old name
        // (or at an unresolved @DEFAULT_SINK@). Never guess among multiple sinks.
        if sink.is_none() && default_sink != "@DEFAULT_SINK@" {
            sink = allow_missing(self.get_sink_info("@DEFAULT_SINK@").await)?;
        }
        if let Some((_, name, cvol, muted)) = &sink {
            on_sink(name, volume_to_pct(cvol), *muted);
        }
        let mut sinks = parse_device_list(&self.list(PA_COMMAND_GET_SINK_INFO_LIST).await?, "");
        if let (None, [device]) = (&sink, sinks.as_slice()) {
            if device.name != default_sink {
                sink = allow_missing(self.get_sink_info(&device.name).await)?;
                if let Some((_, name, cvol, muted)) = &sink {
                    on_sink(name, volume_to_pct(cvol), *muted);
                }
            }
        }
        let (_, sink_name, cvol, muted) = sink.unwrap_or_default();
        for device in &mut sinks {
            device.is_default = device.name == sink_name;
        }
        let channels = cvol.len().max(1);
        let volume_pct = volume_to_pct(&cvol);
        let mic_muted = if !source_name.is_empty() {
            allow_missing(self.get_source_info(&source_name).await)?.is_some_and(|(_, _, _, m)| m)
        } else {
            false
        };
        let sources = parse_device_list(
            &self.list(PA_COMMAND_GET_SOURCE_INFO_LIST).await?,
            &source_name,
        )
        .into_iter()
        .filter(|s| !s.name.ends_with(".monitor"))
        .collect();
        let streams = parse_sink_input_list(&self.list(PA_COMMAND_GET_SINK_INPUT_INFO_LIST).await?);
        let source_output_apps =
            parse_source_output_apps(&self.list(PA_COMMAND_GET_SOURCE_OUTPUT_INFO_LIST).await?);
        Ok((
            AudioState {
                available: !sink_name.is_empty(),
                volume_pct,
                muted,
                mic_muted,
                sink_name,
                source_name,
                sinks,
                sources,
                streams,
            },
            channels,
            source_output_apps,
        ))
    }
}

fn allow_missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

fn parse_device_list(body: &[u8], default_name: &str) -> Vec<AudioDeviceInfo> {
    let mut r = TagReader::new(body);
    let mut out = Vec::new();
    while r.pos < body.len() {
        let Some(index) = r.read_u32() else { break };
        let Some(Some(name)) = r.read_string() else {
            break;
        };
        let desc = r.read_string().unwrap_or(None).unwrap_or_default();
        if r.skip_sample_spec().is_none() || r.skip_channel_map().is_none() {
            break;
        }
        if r.read_u32().is_none() {
            break;
        }
        let Some(cvol) = r.read_cvolume() else { break };
        let Some(muted) = r.read_bool() else { break };
        if r.read_u32().is_none()
            || r.read_string().is_none()
            || r.read_usec().is_none()
            || r.read_string().is_none()
            || r.read_u32().is_none()
        {
            break;
        }
        if r.read_proplist().is_none()
            || r.read_usec().is_none()
            || r.read_volume_single().is_none()
            || r.read_u32().is_none()
            || r.read_u32().is_none()
            || r.read_u32().is_none()
        {
            break;
        }
        let Some(n_ports) = r.read_u32() else { break };
        for _ in 0..n_ports.min(64) {
            if r.read_string().is_none()
                || r.read_string().is_none()
                || r.read_u32().is_none()
                || r.read_u32().is_none()
                || r.read_string().is_none() // availability group (since v34)
                || r.read_u32().is_none()
            // port type (since v34)
            {
                return out;
            }
        }
        if r.read_string().is_none() {
            break;
        }
        if let Some(n_formats) = r.read_u8_val() {
            for _ in 0..n_formats.min(32) {
                let _ = r.skip_any();
            }
        } else {
            break;
        }
        out.push(AudioDeviceInfo {
            index,
            description: if desc.is_empty() { name.clone() } else { desc },
            is_default: name == default_name,
            name,
            volume_pct: volume_to_pct(&cvol),
            muted,
        });
    }
    out
}

fn parse_sink_input_list(body: &[u8]) -> Vec<AudioStreamInfo> {
    let mut r = TagReader::new(body);
    let mut out = Vec::new();
    while r.pos < body.len() {
        let Some(index) = r.read_u32() else { break };
        let name = r.read_string().unwrap_or(None).unwrap_or_default();
        if r.read_u32().is_none() || r.read_u32().is_none() || r.read_u32().is_none() {
            break;
        }
        if r.skip_sample_spec().is_none() || r.skip_channel_map().is_none() {
            break;
        }
        let Some(cvol) = r.read_cvolume() else { break };
        if r.read_usec().is_none()
            || r.read_usec().is_none()
            || r.read_string().is_none()
            || r.read_string().is_none()
        {
            break;
        }
        let Some(muted) = r.read_bool() else { break };
        let Some(props) = r.read_proplist() else {
            break;
        };
        let Some(corked) = r.read_bool() else { break };
        if r.read_bool().is_none() || r.read_bool().is_none() || r.skip_any().is_none() {
            break;
        }
        let app_name = props
            .get("application.name")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.clone());
        let media_name = props.get("media.name").cloned().unwrap_or_default();
        out.push(AudioStreamInfo {
            index,
            app_name,
            media_name,
            volume_pct: volume_to_pct(&cvol),
            muted,
            corked,
        });
    }
    out
}

fn parse_source_output_apps(body: &[u8]) -> Vec<String> {
    let mut r = TagReader::new(body);
    let mut out = Vec::new();
    while r.pos < body.len() {
        if r.read_u32().is_none()
            || r.read_string().is_none()
            || r.read_u32().is_none()
            || r.read_u32().is_none()
            || r.read_u32().is_none()
        {
            break;
        }
        if r.skip_sample_spec().is_none() || r.skip_channel_map().is_none() {
            break;
        }
        if r.read_usec().is_none()
            || r.read_usec().is_none()
            || r.read_string().is_none()
            || r.read_string().is_none()
        {
            break;
        }
        let Some(props) = r.read_proplist() else {
            break;
        };
        if r.read_bool().is_none()
            || r.read_cvolume().is_none()
            || r.read_bool().is_none()
            || r.read_bool().is_none()
            || r.read_bool().is_none()
        {
            break;
        }
        let _ = r.skip_any(); // format_info
        if let Some(app) = props.get("application.name").filter(|s| !s.is_empty()) {
            let lower = app.to_ascii_lowercase();
            if !lower.contains("kaze-shell")
                && !lower.contains("kaze-spectrum")
                && !out.contains(app)
            {
                out.push(app.clone());
            }
        }
    }
    out
}

fn parse_server_info(body: &[u8]) -> Option<(String, String)> {
    let mut r = TagReader::new(body);
    let _pkg_name = r.read_string()?;
    let _pkg_ver = r.read_string()?;
    let _user = r.read_string()?;
    let _host = r.read_string()?;
    r.skip_sample_spec()?;
    let default_sink = r.read_string()?.unwrap_or_default();
    let default_source = r.read_string()?.unwrap_or_default();
    Some((default_sink, default_source))
}

fn parse_device_volume_mute(body: &[u8]) -> Option<(u32, String, Vec<u32>, bool)> {
    let mut r = TagReader::new(body);
    let index = r.read_u32()?;
    let name = r.read_string()??;
    let _desc = r.read_string()?;
    r.skip_sample_spec()?;
    r.skip_channel_map()?;
    let _owner_module = r.read_u32()?;
    let cvol = r.read_cvolume()?;
    let mute = r.read_bool()?;
    Some((index, name, cvol, mute))
}

pub fn pulse_socket_path() -> Option<PathBuf> {
    let rt = env::var("XDG_RUNTIME_DIR").ok()?;
    if rt.is_empty() {
        return None;
    }
    Some(PathBuf::from(rt).join("pulse").join("native"))
}

fn read_pulse_cookie() -> Vec<u8> {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if let Ok(bytes) = fs::read(PathBuf::from(xdg).join("pulse").join("cookie")) {
            if bytes.len() == 256 {
                return bytes;
            }
        }
    }
    if let Ok(home) = env::var("HOME") {
        for rel in [".config/pulse/cookie", ".pulse-cookie"] {
            if let Ok(bytes) = fs::read(PathBuf::from(&home).join(rel)) {
                if bytes.len() == 256 {
                    return bytes;
                }
            }
        }
    }
    vec![0u8; 256]
}

pub async fn run_audio_task(
    event_tx: CalloopSender<SystemEvent>,
    privacy_tx: mpsc::UnboundedSender<PrivacyUpdate>,
    cmd_rx: mpsc::UnboundedReceiver<AudioCmd>,
) {
    if let Some(socket) = pulse_socket_path() {
        observe_audio(&socket, event_tx, privacy_tx, cmd_rx).await;
    }
}

const FIRST_RETRY: Duration = Duration::from_millis(250);
const MAX_RETRY_CAP: Duration = Duration::from_secs(1);
const MAX_RETRIES_WITH_SOCKET: u8 = 16;

async fn wait_to_reconnect(
    socket: &Path,
    cmds: &mut mpsc::UnboundedReceiver<AudioCmd>,
    delay: &mut Option<Duration>,
    attempts: &mut u8,
    spectrum: &mut SpectrumMonitor,
    events: &CalloopSender<SystemEvent>,
) -> bool {
    let wait = *delay;
    let retry = async {
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        } else {
            // Wait for the shared filesystem watcher if the service is still down.
            std::future::pending::<()>().await;
        }
    };
    tokio::pin!(retry);
    loop {
        tokio::select! {
            _ = &mut retry => {
                *attempts = attempts.saturating_add(1);
                let keep_retrying = socket.exists() && *attempts < MAX_RETRIES_WITH_SOCKET;
                *delay = wait.and_then(|d| {
                    let next = (d * 2).min(MAX_RETRY_CAP);
                    if keep_retrying || d < MAX_RETRY_CAP {
                        Some(next)
                    } else {
                        None
                    }
                });
                return true;
            }
            cmd = cmds.recv() => match cmd {
                Some(AudioCmd::SocketChanged { .. }) => {
                    *delay = Some(FIRST_RETRY);
                    *attempts = 0;
                    return true;
                }
                Some(AudioCmd::SetSpectrumSubscribers { count, fps }) => {
                    spectrum.set_demand(count, fps, events);
                }
                Some(AudioCmd::SpectrumNativePlayback(active)) => spectrum.set_native_playback(active, events),
                Some(_) => {}, // Never replay stale device commands after reconnect.
                None => return false,
            }
        }
    }
}

fn socket_identity(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

async fn observe_audio(
    socket: &Path,
    event_tx: CalloopSender<SystemEvent>,
    privacy_tx: mpsc::UnboundedSender<PrivacyUpdate>,
    mut cmd_rx: mpsc::UnboundedReceiver<AudioCmd>,
) {
    let mut retry = Some(FIRST_RETRY);
    let mut attempts: u8 = 0;
    let mut spectrum = SpectrumMonitor::default();
    // A change during reconnect may already be in the first usable snapshot.
    let mut last_volume = None;
    loop {
        let listener = socket_identity(socket);
        let connection = tokio::time::timeout(REQUEST_TIMEOUT, async {
            let mut conn = PulseConn::connect_at(socket).await?;
            let initial = conn.fetch_state(|_, _, _| {}).await?;
            Ok::<_, io::Error>((conn, initial))
        })
        .await;
        if let Ok(Ok((mut conn, (state, mut sink_channels, mic_apps)))) = connection {
            let connected_at = tokio::time::Instant::now();
            spectrum.set_sink(Some(&state), &event_tx);
            let _ = privacy_tx.send(PrivacyUpdate::PulseMicApps(mic_apps));
            let _ = event_tx.send(SystemEvent::AudioChanged {
                state: state.clone(),
                trigger_osd: volume_osd(&mut last_volume, &state),
            });
            let mut last_state = state;

            loop {
                let state_changed = conn.state_changed;
                tokio::select! {
                    event = async {
                        if state_changed { Ok::<_, io::Error>(true) } else {
                            let data = conn.read_packet().await?;
                            let mut packet = TagReader::new(&data);
                            match packet.read_u32() {
                                Some(PA_COMMAND_ERROR) if packet.read_u32().is_some()
                                    && packet.read_u32() == Some(PA_ERR_CONNECTIONTERMINATED) => {
                                    Err(io::ErrorKind::ConnectionAborted.into())
                                }
                                opcode => Ok(opcode == Some(PA_COMMAND_SUBSCRIBE_EVENT)),
                            }
                        }
                    } => {
                        match event {
                            Ok(false) => continue,
                            Err(_) => break,
                            Ok(true) => conn.state_changed = false,
                        }
                        let fetch = conn.fetch_state(|name, volume, muted| {
                            // Publish the sampled default sink without waiting for stream/device lists.
                            if last_state.available && name == last_state.sink_name
                                && (last_state.volume_pct != volume || last_state.muted != muted)
                            {
                                last_state.volume_pct = volume;
                                last_state.muted = muted;
                                if let Some(sink) = last_state.sinks.iter_mut().find(|s| s.is_default) {
                                    sink.volume_pct = volume;
                                    sink.muted = muted;
                                }
                                let _ = event_tx.send(SystemEvent::AudioChanged {
                                    trigger_osd: volume_osd(&mut last_volume, &last_state),
                                    state: last_state.clone(),
                                });
                            }
                        });
                        let Ok(Ok((st, ch, mic_apps))) = tokio::time::timeout(REQUEST_TIMEOUT, fetch).await else { break; };
                        sink_channels = ch;
                        let _ = privacy_tx.send(PrivacyUpdate::PulseMicApps(mic_apps));
                        spectrum.set_sink(Some(&st), &event_tx);
                        if last_state != st {
                            let trigger = volume_osd(&mut last_volume, &st)
                                .or_else(|| mic_osd(&last_state, &st));
                            let _ = event_tx.send(SystemEvent::AudioChanged {
                                state: st.clone(), trigger_osd: trigger,
                            });
                            last_state = st;
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        let Some(cmd) = cmd else { return };
                        if let AudioCmd::SetSpectrumSubscribers { count, fps } = cmd {
                            spectrum.set_demand(count, fps, &event_tx);
                            continue;
                        }
                        if let AudioCmd::SpectrumNativePlayback(active) = cmd {
                            spectrum.set_native_playback(active, &event_tx);
                            continue;
                        }
                        if let AudioCmd::SocketChanged { core } = cmd {
                            // Re-subscribe on a new graph or Pulse listener, even without EOF.
                            if core || socket_identity(socket) != listener {
                                retry = Some(FIRST_RETRY);
                                attempts = 0;
                                break;
                            }
                            continue;
                        }
                        let cur = &last_state;
                        let res = tokio::time::timeout(REQUEST_TIMEOUT, async { match cmd {
                                AudioCmd::StepVolume(delta) if !cur.sink_name.is_empty() => {
                                    let next_pct = (i32::from(cur.volume_pct) + delta)
                                        .clamp(0, i32::from(PA_VOLUME_MAX_PCT)) as u8;
                                    let cvol = vec![pct_to_pa_volume(next_pct); sink_channels.max(1)];
                                    conn.set_sink_volume(&cur.sink_name, &cvol).await
                                }
                                AudioCmd::SetVolume(pct) if !cur.sink_name.is_empty() => {
                                    let clamped = pct.min(PA_VOLUME_MAX_PCT);
                                    let cvol = vec![pct_to_pa_volume(clamped); sink_channels.max(1)];
                                    conn.set_sink_volume(&cur.sink_name, &cvol).await
                                }
                                AudioCmd::ToggleMute if !cur.sink_name.is_empty() => {
                                    conn.set_sink_mute(&cur.sink_name, !cur.muted).await
                                }
                                AudioCmd::ToggleMicMute if !cur.source_name.is_empty() => {
                                    conn.set_source_mute(&cur.source_name, !cur.mic_muted).await
                                }
                                AudioCmd::SetDefaultSink(ref name) => {
                                    conn.set_default_sink(name).await
                                }
                                AudioCmd::SetDefaultSource(ref name) => {
                                    conn.set_default_source(name).await
                                }
                                AudioCmd::SetStreamVolume { index, pct } => {
                                    conn.set_sink_input_volume(index, pct.min(PA_VOLUME_MAX_PCT)).await
                                }
                                AudioCmd::SetStreamMute { index, muted } => {
                                    conn.set_sink_input_mute(index, muted).await
                                }
                                _ => Ok(()),
                        } }).await;
                        if !matches!(res, Ok(Ok(())))
                            && !matches!(res, Ok(Err(ref err)) if err.kind() == io::ErrorKind::NotFound)
                        {
                            break;
                        }
                        let Ok(Ok((st, ch, mic_apps))) = tokio::time::timeout(REQUEST_TIMEOUT, conn.fetch_state(|_, _, _| {})).await else { break; };
                        sink_channels = ch;
                        let _ = privacy_tx.send(PrivacyUpdate::PulseMicApps(mic_apps));
                        spectrum.set_sink(Some(&st), &event_tx);
                        let changed_volume = volume_osd(&mut last_volume, &st);
                        let trigger = match cmd {
                            AudioCmd::StepVolume(_) | AudioCmd::SetVolume(_) | AudioCmd::ToggleMute if st.available => Some(OsdKind::Volume),
                            AudioCmd::ToggleMicMute if !st.source_name.is_empty() => Some(OsdKind::Mic),
                            _ => changed_volume.or_else(|| mic_osd(&last_state, &st)),
                        };
                        let _ = event_tx.send(SystemEvent::AudioChanged {
                            state: st.clone(),
                            trigger_osd: trigger,
                        });
                        last_state = st;
                    }
                }
            }
            spectrum.set_sink(None, &event_tx);
            let _ = privacy_tx.send(PrivacyUpdate::PulseMicApps(Vec::new()));
            let _ = event_tx.send(SystemEvent::AudioChanged {
                state: AudioState::default(),
                trigger_osd: None,
            });
            if connected_at.elapsed() >= Duration::from_secs(4) {
                retry = Some(FIRST_RETRY);
                attempts = 0;
            }
        }
        if !wait_to_reconnect(
            socket,
            &mut cmd_rx,
            &mut retry,
            &mut attempts,
            &mut spectrum,
            &event_tx,
        )
        .await
        {
            return;
        }
    }
}

/// Pure-Rust 256-point Hann-windowed radix-2 Cooley-Tukey FFT binned into `n_bars` (`0..=100`).
pub fn compute_spectrum_bars(samples: &[i16], n_bars: usize) -> Vec<u8> {
    const N: usize = 256;
    if n_bars == 0 || samples.len() < N {
        return vec![0u8; n_bars];
    }
    let mut re = [0.0f32; N];
    let mut im = [0.0f32; N];
    for i in 0..N {
        let hann = 0.5 * (1.0 - ((2.0 * PI * i as f32) / ((N - 1) as f32)).cos());
        re[i] = (f32::from(samples[i]) / 32768.0) * hann;
    }

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..N {
        let mut bit = N >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2usize;
    while len <= N {
        let half = len / 2;
        let angle = -2.0 * PI / (len as f32);
        for start in (0..N).step_by(len) {
            for k in 0..half {
                let theta = angle * (k as f32);
                let (sin_t, cos_t) = theta.sin_cos();
                let u_re = re[start + k];
                let u_im = im[start + k];
                let v_re = re[start + k + half] * cos_t - im[start + k + half] * sin_t;
                let v_im = re[start + k + half] * sin_t + im[start + k + half] * cos_t;
                re[start + k] = u_re + v_re;
                im[start + k] = u_im + v_im;
                re[start + k + half] = u_re - v_re;
                im[start + k + half] = u_im - v_im;
            }
        }
        len <<= 1;
    }

    let usable = N / 2;
    let bins_per_bar = (usable / n_bars.max(1)).max(1);
    let mut bars = Vec::with_capacity(n_bars);
    for b in 0..n_bars {
        let lo = 1 + b * bins_per_bar;
        let hi = ((b + 1) * bins_per_bar + 1).min(usable);
        let mut peak = 0.0f32;
        for idx in lo..hi {
            let mag = (re[idx] * re[idx] + im[idx] * im[idx]).sqrt() / (N as f32 * 0.25);
            if mag > peak {
                peak = mag;
            }
        }
        bars.push((peak * 100.0).round().clamp(0.0, 100.0) as u8);
    }
    bars
}

fn volume_osd(last: &mut Option<(String, u8, bool)>, state: &AudioState) -> Option<OsdKind> {
    if !state.available {
        return None;
    }
    let previous = last.replace((state.sink_name.clone(), state.volume_pct, state.muted));
    previous
        .is_some_and(|(name, volume, muted)| {
            name == state.sink_name && (volume != state.volume_pct || muted != state.muted)
        })
        .then_some(OsdKind::Volume)
}

fn mic_osd(prev: &AudioState, next: &AudioState) -> Option<OsdKind> {
    (prev.source_name == next.source_name
        && !next.source_name.is_empty()
        && prev.mic_muted != next.mic_muted)
        .then_some(OsdKind::Mic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn packet_read_can_resume_after_a_command_interrupts_a_partial_frame() {
        let (client, mut server) = UnixStream::pair().expect("socket pair");
        let mut conn = PulseConn::new(client);
        let mut header = [0; 20];
        header[..4].copy_from_slice(&3_u32.to_be_bytes());
        server.write_all(&header).await.expect("header");
        server.write_all(&[1]).await.expect("first payload byte");
        assert!(
            tokio::time::timeout(Duration::from_millis(20), conn.read_packet())
                .await
                .is_err()
        );
        server.write_all(&[2, 3]).await.expect("remaining payload");
        assert_eq!(conn.read_packet().await.expect("resumed packet"), [1, 2, 3]);
    }

    enum SinkChange {
        Volume(u8),
        BurstOnQuery(oneshot::Receiver<()>),
        Remove,
        New { index: u32, volume: u8 },
        TerminateOnList,
    }

    async fn serve_test_sink(
        stream: UnixStream,
        volume: u8,
        index: u32,
        mut changes: mpsc::UnboundedReceiver<SinkChange>,
        subscribed: oneshot::Sender<()>,
    ) {
        let mut conn = PulseConn::new(stream);
        let mut subscribed = Some(subscribed);
        let mut sink = Some((index, volume));
        let mut default = "test-sink";
        let mut terminated = false;
        let mut burst = None;
        let mut hold_list = None;
        loop {
            let (cmd, tag, name) = tokio::select! {
                result = conn.read_packet() => {
                    let Ok(body) = result else { break; };
                    let mut r = TagReader::new(&body);
                    let cmd = r.read_u32().expect("opcode");
                    let tag = r.read_u32().expect("tag");
                    let name = if cmd == PA_COMMAND_GET_SINK_INFO {
                        assert_eq!(r.read_u32(), Some(PA_INVALID_INDEX));
                        r.read_string().expect("lookup by name")
                    } else { None };
                    (cmd, tag, name)
                }
                Some(change) = changes.recv() => {
                    let (kind, index) = match change {
                        SinkChange::Volume(pct) => {
                            let (index, volume) = sink.as_mut().expect("live sink");
                            *volume = pct;
                            (0x10, *index) // sink CHANGE
                        }
                        SinkChange::BurstOnQuery(release) => {
                            burst = Some(release);
                            let (index, volume) = sink.as_mut().expect("live sink");
                            *volume = 0;
                            (0x10, *index)
                        }
                        SinkChange::Remove => (0x20, sink.take().expect("old sink").0),
                        SinkChange::New { index, volume } => {
                            sink = Some((index, volume));
                            default = "removed-default";
                            (0, index) // sink NEW
                        }
                        SinkChange::TerminateOnList => {
                            terminated = true;
                            (0x17, u32::MAX) // server CHANGE
                        }
                    };
                    for (kind, index) in [(kind, index), (0x17, u32::MAX)] {
                        let mut w = TagWriter::default();
                        w.put_u32(PA_COMMAND_SUBSCRIBE_EVENT);
                        w.put_u32(u32::MAX);
                        w.put_u32(kind); // sink event, followed by server CHANGE
                        w.put_u32(index);
                        conn.send_packet(&w.finish()).await.expect("notify topology or volume change");
                    }
                    continue;
                }
            };
            let mut w = TagWriter::default();
            if let Some(code) = match cmd {
                PA_COMMAND_GET_SINK_INFO_LIST if terminated => Some(PA_ERR_CONNECTIONTERMINATED),
                PA_COMMAND_GET_SINK_INFO
                    if sink.is_none() || name.as_deref() != Some("test-sink") =>
                {
                    Some(PA_ERR_NOENTITY)
                }
                _ => None,
            } {
                w.put_u32(PA_COMMAND_ERROR);
                w.put_u32(tag);
                w.put_u32(code);
                conn.send_packet(&w.finish())
                    .await
                    .expect("report Pulse error");
                continue;
            }
            w.put_u32(PA_COMMAND_REPLY);
            w.put_u32(tag);
            match cmd {
                8 | 9 => w.put_u32(35),
                35 => {
                    if let Some(tx) = subscribed.take() {
                        let _ = tx.send(());
                    }
                }
                20 => {
                    for field in ["PulseAudio", "35", "user", "host"] {
                        w.put_string(field);
                    }
                    w.put_sample_spec(3, 2, 48_000);
                    w.put_string(default);
                    w.put_null_string();
                }
                21 | 22 => {
                    if let Some((index, volume)) = sink {
                        w.put_u32(index);
                        w.put_string("test-sink");
                        w.put_string("Test Sink");
                        w.put_sample_spec(3, 2, 48_000);
                        w.put_channel_map(&[1, 2]);
                        w.put_u32(0);
                        w.put_cvolume(&[pct_to_pa_volume(volume); 2]);
                        w.put_bool(false);
                        if cmd == PA_COMMAND_GET_SINK_INFO_LIST {
                            let latency = [TAG_USEC, 0, 0, 0, 0, 0, 0, 0, 0];
                            w.put_u32(PA_INVALID_INDEX);
                            w.put_null_string();
                            w.buf.extend_from_slice(&latency);
                            w.put_string("pipewire");
                            w.put_u32(0);
                            w.put_proplist(&[]);
                            w.buf.extend_from_slice(&latency);
                            w.buf.extend_from_slice(&[TAG_VOLUME, 0, 1, 0, 0]);
                            for _ in 0..4 {
                                w.put_u32(0);
                            }
                            w.put_null_string();
                            w.put_u8(0);
                        }
                    }
                }
                24 | 30 | 32 => {}
                _ => panic!("unexpected test command {cmd}"),
            }
            if cmd == PA_COMMAND_GET_SINK_INFO {
                if let Some(release) = burst.take() {
                    // Arrive while the client is still waiting for the now-stale sink reply.
                    let (index, volume) = sink.as_mut().expect("live sink");
                    for pct in [50, 100, 25, 75, 40, 60] {
                        *volume = pct;
                        for _ in 0..12 {
                            let mut event = TagWriter::default();
                            for field in [PA_COMMAND_SUBSCRIBE_EVENT, u32::MAX, 0x10, *index] {
                                event.put_u32(field);
                            }
                            conn.send_packet(&event.finish())
                                .await
                                .expect("interleaved change");
                        }
                    }
                    hold_list = Some((false, release));
                }
            } else if cmd == PA_COMMAND_GET_SINK_INFO_LIST {
                match hold_list.take() {
                    Some((false, release)) => hold_list = Some((true, release)),
                    Some((true, release)) => {
                        release.await.expect("test releases delayed list");
                    }
                    None => {}
                }
            }
            if conn.send_packet(&w.finish()).await.is_err() {
                break;
            }
        }
    }

    async fn audio_event(
        events: &calloop::channel::Channel<SystemEvent>,
    ) -> (AudioState, Option<OsdKind>) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(SystemEvent::AudioChanged { state, trigger_osd }) = events.try_recv() {
                    return (state, trigger_osd);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("audio state event")
    }

    #[tokio::test]
    async fn socket_replacement_takes_fresh_snapshot_and_subscribes_to_real_volume_changes() {
        use tokio::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("kaze-audio-test-{}", std::process::id()));
        fs::create_dir(&dir).expect("private audio fixture directory");
        let socket = dir.join("native");
        let first = UnixListener::bind(&socket).expect("bind original server");
        let (ev_tx, ev_rx) = calloop::channel::channel();
        let (privacy_tx, _privacy_rx) = mpsc::unbounded_channel();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = tokio::spawn({
            let socket = socket.clone();
            async move { observe_audio(&socket, ev_tx, privacy_tx, cmd_rx).await }
        });
        let (changes, rx) = mpsc::unbounded_channel();
        let (sub_tx, sub_rx) = oneshot::channel();
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), first.accept())
            .await
            .expect("first connects")
            .expect("first accepts");
        let server = tokio::spawn(serve_test_sink(stream, 35, 1, rx, sub_tx));
        sub_rx.await.expect("first subscribes");
        let (initial, osd) = audio_event(&ev_rx).await;
        assert_eq!((initial.volume_pct, osd), (35, None));
        drop(changes);
        drop(first);
        fs::remove_file(&socket).expect("remove original socket");
        server.abort();
        assert!(!audio_event(&ev_rx).await.0.available);

        let restarted = UnixListener::bind(&socket).expect("bind replacement server");
        // EOF alone must reconnect, even if no filesystem notification reaches us.
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), restarted.accept())
            .await
            .expect("reconnect")
            .expect("replacement accepts");
        let (changes, rx) = mpsc::unbounded_channel();
        let (sub_tx, sub_rx) = oneshot::channel();
        let server = tokio::spawn(serve_test_sink(stream, 50, 17, rx, sub_tx));
        sub_rx.await.expect("replacement subscribes");
        let (initial, osd) = audio_event(&ev_rx).await;
        assert_eq!((initial.volume_pct, osd), (50, Some(OsdKind::Volume)));
        changes
            .send(SinkChange::Volume(64))
            .expect("change sink volume");
        let (next, osd) = audio_event(&ev_rx).await;
        assert_eq!((next.volume_pct, osd), (64, Some(OsdKind::Volume)));

        // PipeWire core restarts can leave the pulse listener and client socket alive.
        cmd_tx
            .send(AudioCmd::SocketChanged { core: true })
            .expect("core replacement");
        assert!(!audio_event(&ev_rx).await.0.available);
        server.await.expect("old subscription is closed");
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), restarted.accept())
            .await
            .expect("reconnect without EOF")
            .expect("same listener accepts");
        let (changes, rx) = mpsc::unbounded_channel();
        let (sub_tx, sub_rx) = oneshot::channel();
        let server = tokio::spawn(serve_test_sink(stream, 64, 21, rx, sub_tx));
        sub_rx.await.expect("subscribe again");
        assert_eq!(audio_event(&ev_rx).await.1, None);
        changes
            .send(SinkChange::Volume(75))
            .expect("change sink volume after core restart");
        let (next, osd) = audio_event(&ev_rx).await;
        assert_eq!((next.volume_pct, osd), (75, Some(OsdKind::Volume)));

        // A still-connected Pulse server can lose every sink and report NOENTITY.
        changes.send(SinkChange::Remove).expect("remove last sink");
        let (removed, osd) = audio_event(&ev_rx).await;
        assert!(!removed.available);
        assert_eq!(osd, None);
        changes
            .send(SinkChange::New {
                index: 40,
                volume: 75,
            })
            .expect("re-index sink");
        let (restored, osd) = audio_event(&ev_rx).await;
        assert!(restored.available);
        assert_eq!(restored.sinks[0].index, 40);
        assert!(restored.sinks[0].is_default);
        assert_eq!(osd, None);
        changes
            .send(SinkChange::Volume(55))
            .expect("change re-indexed sink");
        let (next, osd) = audio_event(&ev_rx).await;
        assert_eq!((next.volume_pct, osd), (55, Some(OsdKind::Volume)));

        let (release, held) = oneshot::channel();
        changes
            .send(SinkChange::BurstOnQuery(held))
            .expect("burst sink changes");
        let (first, osd) = audio_event(&ev_rx).await;
        assert_eq!((first.volume_pct, osd), (0, Some(OsdKind::Volume)));
        loop {
            let (state, osd) = audio_event(&ev_rx).await;
            assert!(state.available, "burst must not break the subscription");
            if state.volume_pct == 60 {
                assert_eq!(osd, Some(OsdKind::Volume));
                break;
            }
        }
        release
            .send(())
            .expect("release final topology reply after OSD");

        changes
            .send(SinkChange::TerminateOnList)
            .expect("terminate graph without EOF");
        assert!(!audio_event(&ev_rx).await.0.available);
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .expect("client closes terminated subscription")
            .expect("fixture exits");
        drop(cmd_tx);
        task.await.expect("audio task shutdown");
        fs::remove_dir_all(dir).expect("fixture cleanup");
    }

    #[test]
    fn converts_pulse_cvolume_percentages_accurately() {
        assert_eq!(volume_to_pct(&[0, 0]), 0);
        assert_eq!(volume_to_pct(&[PA_VOLUME_NORM, PA_VOLUME_NORM]), 100);
        assert_eq!(volume_to_pct(&[PA_VOLUME_NORM / 2, PA_VOLUME_NORM / 2]), 50);
        assert_eq!(pct_to_pa_volume(100), PA_VOLUME_NORM);
        assert_eq!(pct_to_pa_volume(50), PA_VOLUME_NORM / 2);
        assert_eq!(volume_to_pct(&[pct_to_pa_volume(75)]), 75);
    }

    #[test]
    fn decodes_corked_playback_streams_for_idle_inhibit() {
        let mut w = TagWriter::default();
        w.put_u32(1);
        w.put_string("Playback");
        for id in [0, 4, 6] {
            w.put_u32(id);
        }
        w.put_sample_spec(3, 2, 48_000);
        w.put_channel_map(&[1, 2]);
        w.put_cvolume(&[PA_VOLUME_NORM; 2]);
        for _ in 0..2 {
            w.buf.push(TAG_USEC);
            w.buf.extend_from_slice(&[0; 8]);
        }
        w.put_string("PipeWire");
        w.put_string("PipeWire");
        w.put_bool(false);
        w.put_proplist(&[("application.name", "Player")]);
        w.put_bool(true); // corked
        w.put_bool(true); // has volume
        w.put_bool(true); // writable volume
        w.buf.extend_from_slice(&[TAG_FORMAT_INFO, TAG_U8, 1]);
        w.put_proplist(&[]);
        let streams = parse_sink_input_list(&w.finish());
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].app_name, "Player");
        assert!(streams[0].corked);
    }

    #[test]
    fn decodes_server_info_and_sink_info_tagstructs() {
        let mut sw = TagWriter::default();
        sw.put_string("PulseAudio (on PipeWire 1.2.0)");
        sw.put_string("15.0.0");
        sw.put_string("bench");
        sw.put_string("shell-bench");
        sw.buf.push(TAG_SAMPLE_SPEC);
        sw.buf.extend_from_slice(&[5, 2, 0, 0, 0xbb, 0x80]);
        sw.put_string("@DEFAULT_SINK@");
        sw.put_string("alsa_input.default");
        let (sink, source) = parse_server_info(&sw.finish()).expect("server info");
        assert_eq!(sink, "@DEFAULT_SINK@");
        assert_eq!(source, "alsa_input.default");

        let mut dw = TagWriter::default();
        dw.put_u32(42);
        dw.put_string("alsa_output.default");
        dw.put_string("Built-in Audio");
        dw.buf.push(TAG_SAMPLE_SPEC);
        dw.buf.extend_from_slice(&[5, 2, 0, 0, 0xbb, 0x80]);
        dw.buf.push(TAG_CHANNEL_MAP);
        dw.buf.extend_from_slice(&[2, 1, 2]);
        dw.put_u32(0);
        dw.put_cvolume(&[pct_to_pa_volume(65), pct_to_pa_volume(65)]);
        dw.put_bool(true);
        let (idx, name, vols, muted) = parse_device_volume_mute(&dw.finish()).expect("sink info");
        assert_eq!(name, "alsa_output.default");
        assert_eq!(idx, 42);
        assert_eq!(volume_to_pct(&vols), 65);
        assert!(muted);
    }

    #[test]
    fn fft_detects_sine_wave_frequency_peak() {
        let mut samples = [0i16; 256];
        for (i, slot) in samples.iter_mut().enumerate() {
            let phase = 2.0 * PI * 24.0 * (i as f32) / 256.0;
            *slot = (phase.sin() * 20_000.0) as i16;
        }
        let bars = compute_spectrum_bars(&samples, 20);
        assert_eq!(bars.len(), 20);
        let peak_idx = bars
            .iter()
            .enumerate()
            .max_by_key(|(_, &v)| v)
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        assert!(
            (2..=5).contains(&peak_idx),
            "peak bar={peak_idx}, bars={bars:?}"
        );
    }
}
