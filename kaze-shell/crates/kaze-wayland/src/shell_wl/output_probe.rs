use std::{
    io,
    os::fd::{AsFd, FromRawFd, OwnedFd},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use wayland_client::{
    protocol::{
        wl_buffer::WlBuffer,
        wl_compositor::WlCompositor,
        wl_output::WlOutput,
        wl_region::WlRegion,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::{Event, WlSurface},
    },
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
};

use super::layer_surface::{LayerEvents, LayerShellLayer, LayerSurface, LayerSurfaceConfig};

#[derive(Default)]
pub struct ProbeEvents(Mutex<Option<WlOutput>>);

pub struct OutputProbe {
    layer: Option<LayerSurface>,
    surface: WlSurface,
    buffer: WlBuffer,
    events: Arc<ProbeEvents>,
    deadline: Instant,
    attached: bool,
    finished: bool,
}

impl OutputProbe {
    pub fn new<S>(
        compositor: &WlCompositor,
        shell: &ZwlrLayerShellV1,
        shm: &WlShm,
        timeout: Duration,
        queue: &QueueHandle<S>,
    ) -> io::Result<Self>
    where
        S: Dispatch<WlSurface, Arc<ProbeEvents>>
            + Dispatch<ZwlrLayerSurfaceV1, Arc<LayerEvents>>
            + Dispatch<WlBuffer, ()>
            + Dispatch<WlShmPool, ()>
            + Dispatch<WlRegion, ()>
            + 'static,
    {
        let deadline = Instant::now()
            .checked_add(timeout)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let fd = unsafe { libc::memfd_create(c"kaze-output-probe".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        file.set_len(4)?;
        let events = Arc::new(ProbeEvents::default());
        let surface = compositor.create_surface(queue, Arc::clone(&events));
        let config = LayerSurfaceConfig {
            namespace: "kaze-output-probe".into(),
            layer: LayerShellLayer::Background,
            size: (1, 1),
            default_size: (1, 1),
            exclusive_zone: -1,
            ..LayerSurfaceConfig::default()
        };
        let Some(layer) = LayerSurface::new(shell, surface.clone(), None, config, queue) else {
            if surface.is_alive() {
                surface.destroy();
            }
            return Err(io::ErrorKind::NotConnected.into());
        };
        let pool = shm.create_pool(file.as_fd(), 4, queue, ());
        let buffer = pool.create_buffer(0, 1, 1, 4, Format::Argb8888, queue, ());
        pool.destroy();
        layer.set_click_through(compositor, true, queue);
        layer.commit();
        Ok(Self {
            layer: Some(layer),
            surface,
            buffer,
            events,
            deadline,
            attached: false,
            finished: false,
        })
    }

    pub fn deadline(&self) -> Option<Instant> {
        (!self.finished).then_some(self.deadline)
    }

    pub fn advance(&mut self, now: Instant) -> Option<Option<WlOutput>> {
        let layer = self.layer.as_mut()?;
        let output = self.events.0.lock().expect("probe state").take();
        if output.is_some() || now >= self.deadline || layer.is_closed() {
            self.teardown();
            return Some(output);
        }
        if layer.take_configure().is_some() && !self.attached {
            self.surface.attach(Some(&self.buffer), 0, 0);
            self.surface.damage(0, 0, 1, 1);
            self.surface.commit();
            self.attached = true;
        }
        None
    }

    fn teardown(&mut self) {
        if !self.finished {
            self.finished = true;
            drop(self.layer.take());
            if self.surface.is_alive() {
                self.surface.destroy();
            }
            if self.buffer.is_alive() {
                self.buffer.destroy();
            }
        }
    }
}

impl Drop for OutputProbe {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl<S: Dispatch<WlSurface, Arc<ProbeEvents>>> Dispatch<WlSurface, Arc<ProbeEvents>, S>
    for OutputProbe
{
    fn event(
        _: &mut S,
        _: &WlSurface,
        event: Event,
        events: &Arc<ProbeEvents>,
        _: &Connection,
        _: &QueueHandle<S>,
    ) {
        if let Event::Enter { output } = event {
            events.0.lock().expect("probe state").get_or_insert(output);
        }
    }
}
