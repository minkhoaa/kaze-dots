use super::{
    compute_spectrum_bars, pulse_socket_path, read_pulse_cookie, PulseConn, TagReader, TagWriter,
    PA_COMMAND_AUTH, PA_COMMAND_SET_CLIENT_NAME, PA_INVALID_INDEX, PA_PROTOCOL_VERSION,
    PA_VOLUME_NORM,
};
use calloop::channel::Sender;
use kaze_core::SystemEvent;
use std::{io, time::Duration};
use tokio::{net::UnixStream, task::JoinHandle, time::Instant};

const CREATE_RECORD_STREAM: u32 = 5;
const RECORD_STREAM_KILLED: u32 = 65;
const RECORD_STREAM_SUSPENDED: u32 = 76;
const RECORD_STREAM_MOVED: u32 = 78;
const SAMPLE_RATE: u32 = 16_000;
const SAMPLE_COUNT: usize = 256;

#[derive(Default)]
pub(super) struct SpectrumMonitor {
    sink: Option<String>,
    native_playback: bool,
    pulse_playback: bool,
    fps: Option<u32>,
    task: Option<JoinHandle<()>>,
}

impl SpectrumMonitor {
    pub(super) fn set_sink(
        &mut self,
        state: Option<&kaze_core::AudioState>,
        events: &Sender<SystemEvent>,
    ) {
        let sink = state
            .map(|state| state.sink_name.as_str())
            .filter(|name| !name.is_empty());
        let was_playing = self.playing();
        self.pulse_playback =
            state.is_some_and(|state| state.streams.iter().any(|stream| !stream.corked));
        if self.sink.as_deref() != sink || was_playing != self.playing() {
            self.sink = sink.map(str::to_owned);
            self.restart(events);
        }
    }

    fn playing(&self) -> bool {
        self.native_playback || self.pulse_playback
    }

    pub(super) fn set_native_playback(&mut self, active: bool, events: &Sender<SystemEvent>) {
        let was_playing = self.playing();
        self.native_playback = active;
        if was_playing != self.playing() {
            self.restart(events);
        }
    }

    pub(super) fn set_demand(&mut self, count: usize, fps: u32, events: &Sender<SystemEvent>) {
        let fps = (count != 0).then_some(fps.clamp(5, 60));
        if self.fps != fps {
            self.fps = fps;
            self.restart(events);
        }
    }

    fn restart(&mut self, events: &Sender<SystemEvent>) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = events.send(SystemEvent::AudioSpectrum(Vec::new()));
        }
        if let (Some(sink), Some(fps), true) = (&self.sink, self.fps, self.playing()) {
            let source = format!("{sink}.monitor");
            let events = events.clone();
            self.task = Some(tokio::spawn(async move {
                // A native playback event can precede creation of the Pulse monitor node.
                let monitor = match open_monitor(&source, fps).await {
                    Ok(monitor) => Ok(monitor),
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        open_monitor(&source, fps).await
                    }
                };
                match monitor {
                    Ok((conn, channel)) => {
                        let _ = read_spectrum(conn, channel, fps, &events).await;
                        let _ = events.send(SystemEvent::AudioSpectrum(Vec::new()));
                    }
                    Err(err) => eprintln!("kaze-sys: opening playback monitor {source}: {err}"),
                }
            }));
        }
    }
}

impl Drop for SpectrumMonitor {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn record_request(w: &mut TagWriter, source: &str, fps: u32) {
    let fragment = 2 * (SAMPLE_RATE / fps).max(SAMPLE_COUNT as u32);
    w.put_sample_spec(3, 1, SAMPLE_RATE); // S16LE, mono
    w.put_channel_map(&[0]);
    w.put_u32(PA_INVALID_INDEX);
    w.put_string(source);
    w.put_u32(fragment * 4);
    w.put_bool(false); // corked
    w.put_u32(fragment);
    for _ in 0..5 {
        w.put_bool(false); // remap/remix/fix format, rate and channels
    }
    w.put_bool(true); // don't migrate to another source
    w.put_bool(false); // variable rate
    w.put_bool(false); // no server peak detection; read PCM
    w.put_bool(true); // adjust latency
    w.put_proplist(&[
        ("media.name", "kaze-spectrum-fft"),
        ("application.name", "kaze-shell"),
        ("stream.capture.sink", "true"),
        ("node.dont-fallback", "true"),
    ]);
    w.put_u32(PA_INVALID_INDEX); // no direct sink input
    w.put_bool(false); // early requests
    w.put_bool(true); // passive: let the sink suspend when nothing plays
    w.put_bool(false); // outlive suspend
    w.put_u8(0); // no extended formats
    w.put_cvolume(&[PA_VOLUME_NORM]);
    for _ in 0..5 {
        w.put_bool(false); // muted, volume set, mute set, relative volume, passthrough
    }
}

async fn open_monitor(source: &str, fps: u32) -> io::Result<(PulseConn, u32)> {
    let path = pulse_socket_path().ok_or_else(|| io::Error::other("Pulse socket unavailable"))?;
    let mut conn = tokio::time::timeout(super::REQUEST_TIMEOUT, async {
        let mut conn = PulseConn::new(UnixStream::connect(path).await?);
        let version = conn
            .call(PA_COMMAND_AUTH, |w| {
                w.put_u32(PA_PROTOCOL_VERSION);
                w.put_arbitrary(&read_pulse_cookie());
            })
            .await?;
        if TagReader::new(&version).read_u32().unwrap_or(0) & 0xffff < 22 {
            return Err(io::Error::other(
                "record stream requires Pulse protocol v22 or newer",
            ));
        }
        conn.call(PA_COMMAND_SET_CLIENT_NAME, |w| {
            w.put_proplist(&[("application.name", "kaze-shell")])
        })
        .await?;
        Ok(conn)
    })
    .await??;
    // PipeWire can hold the create reply while a passive sink is suspended.
    // The owning task is cancelled when the visualizer is hidden or the sink changes.
    let reply = tokio::time::timeout(
        Duration::from_secs(2),
        conn.call(CREATE_RECORD_STREAM, |w| record_request(w, source, fps)),
    )
    .await??;
    let channel = record_channel(&reply, source).ok_or_else(|| {
        io::Error::other("record reply did not select the requested playback monitor")
    })?;
    Ok((conn, channel))
}

fn record_channel(reply: &[u8], monitor_source: &str) -> Option<u32> {
    let mut reader = TagReader::new(reply);
    let channel = reader.read_u32()?;
    let _stream = reader.read_u32()?;
    let _maxlength = reader.read_u32()?;
    let _fragsize = reader.read_u32()?;
    if reader.read_byte()? != super::TAG_SAMPLE_SPEC
        || reader.read_byte()? != 3
        || reader.read_byte()? != 1
        || reader.read_u32_raw()? != SAMPLE_RATE
    {
        return None;
    }
    reader.skip_channel_map()?;
    let _source_index = reader.read_u32()?;
    let source = reader.read_string()??;
    (channel != PA_INVALID_INDEX && source == monitor_source).then_some(channel)
}

async fn read_spectrum(
    mut conn: PulseConn,
    channel: u32,
    fps: u32,
    events: &Sender<SystemEvent>,
) -> io::Result<()> {
    let period = Duration::from_secs_f64(1.0 / f64::from(fps));
    let mut next_emit = Instant::now();
    let mut had_signal = false;
    let mut window = [0; SAMPLE_COUNT * 2];
    let mut buffered = 0;
    let mut samples = [0; SAMPLE_COUNT];
    loop {
        let (ch, payload) = conn.read_frame(256 * 1024).await?;
        if ch == PA_INVALID_INDEX {
            let mut r = TagReader::new(&payload);
            let opcode = r.read_u32();
            let _tag = r.read_u32();
            if r.read_u32() == Some(channel) {
                if matches!(opcode, Some(RECORD_STREAM_KILLED | RECORD_STREAM_MOVED)) {
                    return Ok(());
                }
                if opcode == Some(RECORD_STREAM_SUSPENDED) && r.read_bool() == Some(true) {
                    buffered = 0;
                    if std::mem::take(&mut had_signal) {
                        let _ = events.send(SystemEvent::AudioSpectrum(Vec::new()));
                    }
                }
            }
            continue;
        }
        if ch != channel || !payload.len().is_multiple_of(2) {
            continue;
        }
        // A PipeWire quantum may hold less than one FFT window, even with a larger fragsize.
        let n = payload.len().min(window.len());
        window.copy_within(n.., 0);
        let offset = window.len() - n;
        window[offset..].copy_from_slice(&payload[payload.len() - n..]);
        buffered = (buffered + n).min(window.len());
        let now = Instant::now();
        if buffered < window.len() || now < next_emit {
            continue;
        }
        // Keep cadence when the audio quantum is just shorter than our frame period.
        next_emit = if now - next_emit >= period {
            now + period
        } else {
            next_emit + period
        };
        let mut bars = Vec::new();
        if window.iter().any(|&byte| byte != 0) {
            for (sample, bytes) in samples.iter_mut().zip(window.as_chunks::<2>().0) {
                *sample = i16::from_le_bytes(*bytes);
            }
            bars = compute_spectrum_bars(&samples, 20);
            if bars.iter().all(|&level| level == 0) {
                bars.clear();
            }
        }
        let signal = !bars.is_empty();
        // A steady note has a stable spectrum but still drives presentation frames.
        if (signal || had_signal) && events.send(SystemEvent::AudioSpectrum(bars)).is_err() {
            return Ok(());
        }
        had_signal = signal;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn monitor_forwards_only_the_selected_audio_channel_and_releases_the_socket(
    ) -> io::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (stream, mut server) = UnixStream::pair()?;
        let conn = PulseConn::new(stream);
        let (events, received) = calloop::channel::channel();
        let samples: Vec<u8> = (0..SAMPLE_COUNT)
            .flat_map(|i| {
                let phase = std::f32::consts::TAU * 440.0 * i as f32 / SAMPLE_RATE as f32;
                let sample = (phase.sin() * 16_000.0) as i16;
                sample.to_le_bytes()
            })
            .collect();
        let silence = [0; SAMPLE_COUNT * 2];
        let send = async {
            let mut kill = TagWriter::default();
            kill.put_u32(RECORD_STREAM_KILLED);
            kill.put_u32(PA_INVALID_INDEX);
            kill.put_u32(7);
            let kill = kill.finish();
            for (channel, payload, delay) in [
                (6u32, silence.as_slice(), false),
                (7, &samples[..256], false),
                (7, &samples[256..], true),
                (7, samples.as_slice(), true),
                (7, silence.as_slice(), true),
                (7, silence.as_slice(), false),
                (PA_INVALID_INDEX, kill.as_slice(), false),
            ] {
                let mut header = [0u8; 20];
                header[..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
                header[4..8].copy_from_slice(&channel.to_be_bytes());
                server.write_all(&header).await?;
                server.write_all(payload).await?;
                if delay {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            }
            io::Result::Ok(())
        };
        let (read, sent) = tokio::join!(read_spectrum(conn, 7, 60, &events), send);
        read?;
        sent?;
        let Ok(SystemEvent::AudioSpectrum(first)) = received.try_recv() else {
            panic!("short fragments must form a spectrum window");
        };
        assert!(first.iter().any(|&level| level > 0));
        assert!(
            matches!(received.try_recv(), Ok(SystemEvent::AudioSpectrum(bars)) if bars == first)
        );
        assert!(
            matches!(received.try_recv(), Ok(SystemEvent::AudioSpectrum(bars)) if bars.is_empty())
        );
        assert!(received.try_recv().is_err());
        assert_eq!(server.read(&mut [0u8]).await?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn unsubscribing_terminates_an_idle_record_socket() -> io::Result<()> {
        use tokio::io::AsyncReadExt;

        for hide in [false, true] {
            let (stream, mut server) = UnixStream::pair()?;
            let (events, received) = calloop::channel::channel();
            let monitor_events = events.clone();
            let mut monitor = SpectrumMonitor {
                sink: Some("sink".into()),
                fps: Some(30),
                native_playback: true,
                pulse_playback: false,
                task: Some(tokio::spawn(async move {
                    let _ = read_spectrum(PulseConn::new(stream), 7, 30, &monitor_events).await;
                })),
            };
            if hide {
                monitor.set_demand(0, 30, &events);
            } else {
                monitor.set_native_playback(false, &events);
            }
            assert!(monitor.task.is_none());
            assert!(
                matches!(received.try_recv(), Ok(SystemEvent::AudioSpectrum(bars)) if bars.is_empty())
            );
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(1), server.read(&mut [0])).await??,
                0
            );
        }
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires a private PipeWire server playing a tone on its default sink"]
    async fn private_pipewire() -> io::Result<()> {
        let path = pulse_socket_path().expect("private Pulse socket");
        let (audio, ..) = tokio::time::timeout(super::super::REQUEST_TIMEOUT, async {
            PulseConn::connect_at(&path)
                .await?
                .fetch_state(|_, _, _| {})
                .await
        })
        .await??;
        assert!(audio.available);
        let source = format!("{}.monitor", audio.sink_name);
        let (conn, channel) =
            tokio::time::timeout(Duration::from_secs(3), open_monitor(&source, 30)).await??;
        let (events, received) = calloop::channel::channel();
        let read = tokio::spawn(async move { read_spectrum(conn, channel, 30, &events).await });
        let mut frames = 0;
        for _ in 0..100 {
            if matches!(received.try_recv(), Ok(SystemEvent::AudioSpectrum(bars)) if !bars.is_empty())
            {
                frames += 1;
                if frames == 8 {
                    read.abort();
                    return Ok(());
                }
            }
            if read.is_finished() {
                read.await??;
                return Err(io::Error::other(
                    "monitor ended before sending eight frames",
                ));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        read.abort();
        Err(io::Error::other(format!(
            "only {frames} nonzero PCM frames from {source}"
        )))
    }

    #[test]
    fn record_reply_rejects_microphone_fallback() {
        fn reply(source: &str) -> Vec<u8> {
            let mut reply = TagWriter::default();
            for value in [7, 25, 4096, 1024] {
                reply.put_u32(value);
            }
            reply.put_sample_spec(3, 1, SAMPLE_RATE);
            reply.put_channel_map(&[0]);
            reply.put_u32(8);
            reply.put_string(source);
            reply.finish()
        }
        assert_eq!(
            record_channel(&reply("playback.monitor"), "playback.monitor"),
            Some(7)
        );
        assert_eq!(
            record_channel(&reply("microphone"), "playback.monitor"),
            None
        );
        assert_eq!(record_channel(&[], "playback.monitor"), None);
    }

    #[test]
    fn record_request_is_passive_and_targets_only_the_monitor() {
        let mut request = TagWriter::default();
        record_request(&mut request, "sink.monitor", 30);
        let bytes = request.finish();
        let mut r = TagReader::new(&bytes);
        r.skip_sample_spec().expect("sample spec");
        r.skip_channel_map().expect("channel map");
        assert_eq!(r.read_u32(), Some(PA_INVALID_INDEX));
        assert_eq!(r.read_string().flatten().as_deref(), Some("sink.monitor"));
        assert_eq!(r.read_u32(), Some(4264));
        assert_eq!(r.read_bool(), Some(false));
        assert_eq!(r.read_u32(), Some(1066));
        for expected in [false, false, false, false, false, true, false, false, true] {
            assert_eq!(r.read_bool(), Some(expected));
        }
        let props = r.read_proplist().expect("record properties");
        assert_eq!(props["application.name"], "kaze-shell");
        assert_eq!(props["media.name"], "kaze-spectrum-fft");
        assert_eq!(props["stream.capture.sink"], "true");
        assert_eq!(props["node.dont-fallback"], "true");
        assert_eq!(r.read_u32(), Some(PA_INVALID_INDEX));
        assert_eq!(r.read_bool(), Some(false));
        assert_eq!(r.read_bool(), Some(true));
        assert_eq!(r.read_bool(), Some(false));
        assert_eq!(r.read_u8_val(), Some(0));
        assert_eq!(r.read_cvolume(), Some(vec![PA_VOLUME_NORM]));
        for _ in 0..5 {
            assert_eq!(r.read_bool(), Some(false));
        }
        assert_eq!(r.pos, bytes.len());
    }
}
