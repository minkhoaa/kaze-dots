#![deny(clippy::unwrap_used)]

use std::error::Error;
use std::io::Cursor;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kaze_auth::pam_helper_protocol::{read_password, request_header, Reply, Status};
use kaze_dbus::{
    idle::{self, ScreenSaverService},
    zbus::{self, connection::Builder, Connection, Proxy},
};
use kaze_idle::{
    idle_manager::{Action, Behavior, IdleManager},
    IdleNotifier, Notification,
};
use kaze_pipewire::{
    pipewire_spectrum::{PipeWireSpectrum, SpectrumConfig},
    privacy_capture_classification::{classify_capture, AudioConsumer, CaptureKind},
};
use tempfile::TempDir;

struct PrivateBus {
    daemon: Child,
    directory: TempDir,
    address: String,
}

impl PrivateBus {
    fn start() -> Result<Self, Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("bus");
        let config = directory.path().join("bus.conf");
        std::fs::write(&config, format!("<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context='default'><allow send_destination='*'/><allow receive_sender='*'/><allow own='*'/></policy></busconfig>", socket.display()))?;
        let daemon = Command::new("dbus-daemon")
            .args([
                "--nofork",
                "--nopidfile",
                "--print-address=1",
                "--config-file",
            ])
            .arg(&config)
            .stdout(Stdio::piped())
            .spawn()?;
        let mut bus = Self {
            daemon,
            directory,
            address: String::new(),
        };
        use std::io::BufRead;
        let stdout = bus
            .daemon
            .stdout
            .take()
            .ok_or("missing private bus output")?;
        std::io::BufReader::new(stdout).read_line(&mut bus.address)?;
        bus.address = bus.address.trim().to_owned();
        if !bus.address.starts_with("unix:path=") || !bus.directory.path().join("bus").exists() {
            return Err("private bus did not start".into());
        }
        Ok(bus)
    }

    fn builder(&self) -> zbus::Result<Builder<'_>> {
        Builder::address(self.address.as_str())
    }

    async fn connect(&self) -> zbus::Result<Connection> {
        self.builder()?.build().await
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[derive(Default)]
struct TestNotifier(Vec<Notification>);

impl IdleNotifier for TestNotifier {
    fn arm(&mut self, notification: Notification, _timeout_ms: u32, _input_only: bool) -> bool {
        self.0.push(notification);
        true
    }

    fn disarm(&mut self, notification: Notification) {
        self.0.retain(|active| *active != notification);
    }
}

#[tokio::test]
async fn private_screensaver_bus_peer_lifecycle_and_auth_media_pipeline(
) -> Result<(), Box<dyn Error>> {
    let bus = PrivateBus::start()?;
    let service = ScreenSaverService::start(bus.builder()?).await?;
    let client = bus.connect().await?;
    let proxy = Proxy::new(&client, idle::NAME, idle::PATHS[0], idle::NAME).await?;
    let mut count = service.state().subscribe();
    let cookie: u32 = proxy
        .call("Inhibit", &("integration", "audio capture"))
        .await?;
    assert_eq!(*count.borrow_and_update(), 1);
    proxy.call::<_, _, ()>("UnInhibit", &(cookie,)).await?;
    assert_eq!(*count.borrow_and_update(), 0);
    drop(proxy);
    client.close().await?;

    let now = std::time::Instant::now();
    let mut idle = IdleManager::default();
    let mut notifier = TestNotifier::default();
    idle.reload(
        [Behavior::new("dim", 10.0, Action::Dim)],
        1.0,
        &mut notifier,
    );
    idle.set_screensaver_locks(1, now, &mut notifier);
    assert!(idle.inhibited());
    idle.set_screensaver_locks(0, now, &mut notifier);
    idle.set_manual_inhibited(true, now, &mut notifier);
    assert!(idle.inhibited());
    idle.set_manual_inhibited(false, now, &mut notifier);
    assert!(idle.inhibited());
    idle.dispatch_deadlines(now + Duration::from_secs(2), &mut notifier);
    assert!(!idle.inhibited());

    let capture = AudioConsumer {
        media_class: "Stream/Input/Video",
        ..AudioConsumer::default()
    };
    assert_eq!(
        classify_capture("Video/Source", "xdph-streaming", "", "", &capture),
        Some(CaptureKind::Screen)
    );

    let mut request = request_header(3)?.to_vec();
    request.extend_from_slice(b"key");
    assert_eq!(&**read_password(Cursor::new(request))?, b"key\0");
    let mut reply_bytes = Vec::new();
    let reply = Reply {
        status: Status::Success,
        pam_code: 0,
    };
    reply.write(&mut reply_bytes)?;
    assert_eq!(reply_bytes.len(), 6);

    let mut spectrum = PipeWireSpectrum::default();
    spectrum.configure(SpectrumConfig {
        smoothing: false,
        ..SpectrumConfig::default()
    });
    spectrum.listen(1, 16);
    let signal: Vec<f32> = (0..8192)
        .map(|index| ((index as f32) * 0.07).sin())
        .collect();
    spectrum.feed_interleaved(&signal, 1, 48_000);
    let changed = spectrum.frame();
    assert!(changed.contains(&1));
    assert_eq!(spectrum.values(1).map(<[f32]>::len), Some(16));
    assert!(spectrum
        .values(1)
        .is_some_and(|values| values.iter().all(|value| value.is_finite())));
    tokio::time::sleep(Duration::from_millis(1)).await;
    Ok(())
}
