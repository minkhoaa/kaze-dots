use super::{apply_input_regions, trim_glibc_heap, UiState};
use kaze_core::config::{WallpaperConfig, WallpaperEasing, WallpaperTransition};
use kaze_core::wallpaper_render::{OverviewBackdrop, TransitionRenderer};
use smithay_client_toolkit::reexports::client::backend::ObjectId;
use smithay_client_toolkit::reexports::client::protocol::wl_shm;
use smithay_client_toolkit::reexports::client::{Proxy, QueueHandle};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerSurface, LayerSurfaceConfigure,
};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::Shm;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

smithay_client_toolkit::reexports::client::delegate_noop!(UiState: ignore WpViewporter);
smithay_client_toolkit::reexports::client::delegate_noop!(UiState: ignore WpViewport);

struct Frame {
    pool: SlotPool,
    buffer: Buffer,
    size: (i32, i32),
    byte_len: usize,
}

impl Frame {
    fn new(shm: &Shm, (width, height): (i32, i32), pixels: &[u8]) -> Option<Self> {
        let mut pool = SlotPool::new(pixels.len().max(4096), shm).ok()?;
        let (buffer, canvas) = pool
            .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)
            .ok()?;
        canvas[..pixels.len()].copy_from_slice(pixels);
        Some(Self {
            pool,
            buffer,
            size: (width, height),
            byte_len: pixels.len(),
        })
    }

    fn snapshot(&mut self, size: (i32, i32)) -> Vec<u8> {
        // Only read our buffer. Neither the compositor nor the shell writes it while attached.
        let pixels = &self.pool.raw_data_mut(&self.buffer.slot())[..self.byte_len];
        if self.size == size {
            pixels.to_vec()
        } else {
            // Compact frames store one pixel; effects still blend at the output size.
            pixels.repeat(size.0 as usize * size.1 as usize)
        }
    }
}

struct Transition {
    started_at: Instant,
    duration: Duration,
    easing: WallpaperEasing,
    renderer: TransitionRenderer,
    from: Vec<u8>,
    to: Vec<u8>,
    pool: SlotPool,
    slots: [Buffer; 2],
    last_attached: Option<usize>,
}

impl Transition {
    fn into_snapshot(mut self) -> Vec<u8> {
        if let Some(buffer) = self.last_attached.and_then(|index| self.slots.get(index)) {
            // Reuse the old source allocation; the interrupted effect's SHM and target drop here.
            copy_interrupted_frame(&mut self.from, self.pool.raw_data_mut(&buffer.slot()));
        }
        self.from
    }

    fn draw(
        &mut self,
        layer: &LayerSurface,
        size: (i32, i32),
        viewport: Option<&WpViewport>,
        qh: &QueueHandle<UiState>,
    ) {
        let progress = self
            .easing
            .sample(self.started_at.elapsed().as_secs_f32() / self.duration.as_secs_f32());
        for (index, buffer) in self.slots.iter().enumerate() {
            let Some(canvas) = self.pool.canvas(buffer) else {
                continue;
            };
            if self
                .renderer
                .render(&self.from, &self.to, &mut canvas[..self.to.len()], progress)
                && submit(
                    layer,
                    size,
                    buffer,
                    viewport.map(|vp| (vp, (-1, -1))),
                    Some(qh),
                )
            {
                self.last_attached = Some(index);
                return;
            }
        }
        request_frame(layer, qh);
    }
}

fn copy_interrupted_frame(source: &mut [u8], presented_slot: &[u8]) {
    source.copy_from_slice(&presented_slot[..source.len()]);
}

pub(crate) struct WallpaperSurface {
    viewport: Option<WpViewport>,
    layer: LayerSurface,
    size: (i32, i32),
    configured: bool,
    frame_pending: bool,
    pending: Option<Vec<u8>>,
    resident: Option<Frame>,
    transition: Option<Transition>,
    overview: Option<OverviewBackdrop>,
}

impl Drop for WallpaperSurface {
    fn drop(&mut self) {
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
    }
}

struct OverviewSurface {
    viewport: WpViewport,
    layer: LayerSurface,
    frame: Option<Frame>,
}

impl Drop for OverviewSurface {
    fn drop(&mut self) {
        self.viewport.destroy();
    }
}

#[derive(Default)]
pub(crate) struct WallpaperBackgrounds {
    pub viewporter: Option<WpViewporter>,
    pub surfaces: HashMap<String, WallpaperSurface>,
    by_obj: HashMap<ObjectId, String>,
    overview_active: bool,
    overviews: HashMap<String, OverviewSurface>,
}

impl WallpaperBackgrounds {
    pub fn new(viewporter: Option<WpViewporter>) -> Self {
        Self {
            viewporter,
            ..Self::default()
        }
    }

    pub fn count(&self) -> usize {
        self.surfaces.len() + self.overviews.len()
    }

    pub fn transition_count(&self) -> usize {
        self.surfaces
            .values()
            .filter(|surface| surface.transition.is_some())
            .count()
    }

    pub fn namespaces(&self) -> impl Iterator<Item = String> + '_ {
        self.surfaces
            .keys()
            .map(|out| format!("kaze-wallpaper-{out}"))
            .chain(
                self.overviews
                    .keys()
                    .map(|_| "kaze-overview-backdrop".into()),
            )
    }
}

impl UiState {
    pub fn set_wallpaper_buffer(
        &mut self,
        output: &str,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        overview: Option<OverviewBackdrop>,
        config: &WallpaperConfig,
    ) {
        let size = (width as i32, height as i32);
        if output == "kaze-share"
            || width == 0
            || height == 0
            || pixels.len() != width as usize * height as usize * 4
        {
            return;
        }
        let origin = if config.disc_follow_pointer
            && self
                .pointer_surface
                .as_ref()
                .and_then(|id| self.wallpapers.by_obj.get(id))
                .is_some_and(|name| name == output)
        {
            Some((
                self.pointer_pos.0 as f32 / width as f32,
                self.pointer_pos.1 as f32 / height as f32,
            ))
        } else {
            None
        };
        if let Some(current) = self
            .wallpapers
            .surfaces
            .get_mut(output)
            .filter(|s| s.size == size)
        {
            current.overview = overview;
            if !current.configured {
                current.pending = Some(pixels);
            } else {
                current.replace(&self.shm, &self.qh, pixels, config, origin);
            }
        } else {
            self.remove_wallpaper_for_output(output);
            let Some(layer) =
                self.wallpaper_layer(output, format!("kaze-wallpaper-{output}"), false)
            else {
                return;
            };
            self.wallpapers
                .by_obj
                .insert(layer.wl_surface().id(), output.into());
            let viewport = self
                .wallpapers
                .viewporter
                .as_ref()
                .map(|vp| vp.get_viewport(layer.wl_surface(), &self.qh, ()));
            self.wallpapers.surfaces.insert(
                output.into(),
                WallpaperSurface {
                    viewport,
                    layer,
                    size,
                    configured: false,
                    frame_pending: false,
                    pending: Some(pixels),
                    resident: None,
                    transition: None,
                    overview,
                },
            );
        }
        if self.wallpapers.overview_active {
            self.wallpapers.overviews.remove(output);
            self.open_overview_surface(output);
        }
    }

    pub fn clear_wallpapers(&mut self) {
        self.wallpapers.by_obj.clear();
        self.wallpapers.overviews.clear();
        self.wallpapers.surfaces.clear();
        trim_glibc_heap();
    }

    pub(crate) fn remove_wallpaper_for_output(&mut self, output: &str) {
        self.wallpapers.overviews.remove(output);
        if let Some(wallpaper) = self.wallpapers.surfaces.remove(output) {
            self.wallpapers
                .by_obj
                .remove(&wallpaper.layer.wl_surface().id());
        }
    }

    pub fn set_overview_backdrop(&mut self, enabled: bool) {
        self.wallpapers.overview_active = enabled;
        if enabled {
            let outputs: Vec<_> = self.wallpapers.surfaces.keys().cloned().collect();
            for output in outputs {
                self.open_overview_surface(&output);
            }
        } else {
            self.wallpapers.overviews.clear();
        }
    }

    pub fn overview_backdrop_enabled(&self) -> bool {
        self.wallpapers.overview_active
    }

    fn open_overview_surface(&mut self, output: &str) {
        let Some(viewporter) = &self.wallpapers.viewporter else {
            return;
        };
        if self.wallpapers.overviews.contains_key(output)
            || !self
                .wallpapers
                .surfaces
                .get(output)
                .is_some_and(|s| s.overview.is_some())
        {
            return;
        }
        let Some(layer) = self.wallpaper_layer(output, "kaze-overview-backdrop".into(), true)
        else {
            return;
        };
        let viewport = viewporter.get_viewport(layer.wl_surface(), &self.qh, ());
        self.wallpapers.overviews.insert(
            output.into(),
            OverviewSurface {
                viewport,
                layer,
                frame: None,
            },
        );
    }

    fn wallpaper_layer(
        &self,
        output: &str,
        namespace: String,
        pass_through: bool,
    ) -> Option<LayerSurface> {
        let wl_output = &self
            .outputs_by_obj
            .get(self.output_obj_by_name.get(output)?)?
            .wl_output;
        let shell = self.layer_shell.as_ref()?;
        let wl_surface = self.compositor_state.create_surface(&self.qh);
        if pass_through {
            apply_input_regions(&self.compositor_state, &wl_surface, Some(&[]));
        }
        let layer = shell.create_layer_surface(
            &self.qh,
            wl_surface,
            Layer::Background,
            Some(namespace),
            Some(wl_output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        Some(layer)
    }

    pub(crate) fn wallpaper_configure(
        &mut self,
        id: &ObjectId,
        configure: &LayerSurfaceConfigure,
    ) -> bool {
        if let Some(surface) = self
            .wallpapers
            .by_obj
            .get(id)
            .and_then(|name| self.wallpapers.surfaces.get_mut(name))
        {
            surface.configured = true;
            if let Some(pixels) = surface.pending.take() {
                surface.present_final(&self.shm, &pixels);
                drop(pixels);
                trim_glibc_heap();
            }
            return true;
        }
        if let Some((name, overview)) = self
            .wallpapers
            .overviews
            .iter_mut()
            .find(|(_, overview)| overview.layer.wl_surface().id() == *id)
        {
            let Some((wallpaper, pixels)) = self
                .wallpapers
                .surfaces
                .get(name)
                .and_then(|wallpaper| Some((wallpaper, wallpaper.overview.as_ref()?)))
            else {
                return true;
            };
            let (width, height) = pixels.dimensions();
            let (w, h) = configure.new_size;
            overview.viewport.set_destination(
                if w == 0 { wallpaper.size.0 } else { w as i32 },
                if h == 0 { wallpaper.size.1 } else { h as i32 },
            );
            let size = (width as i32, height as i32);
            if !overview
                .frame
                .as_ref()
                .is_some_and(|frame| frame.size == size)
            {
                overview.frame = Frame::new(&self.shm, size, pixels.pixels());
            }
            if let Some(frame) = overview.frame.as_ref() {
                if !submit(&overview.layer, size, &frame.buffer, None, None) {
                    overview.layer.wl_surface().commit();
                }
            }
            return true;
        }
        false
    }

    pub(crate) fn wallpaper_closed(&mut self, id: &ObjectId) -> bool {
        if let Some(output) = self.wallpapers.by_obj.get(id).cloned() {
            self.remove_wallpaper_for_output(&output);
            return true;
        }
        let before = self.wallpapers.overviews.len();
        self.wallpapers
            .overviews
            .retain(|_, overview| overview.layer.wl_surface().id() != *id);
        before != self.wallpapers.overviews.len()
    }

    pub(crate) fn wallpaper_frame(&mut self, id: &ObjectId) -> bool {
        let Some(surface) = self
            .wallpapers
            .by_obj
            .get(id)
            .and_then(|name| self.wallpapers.surfaces.get_mut(name))
        else {
            return false;
        };
        surface.frame_pending = false;
        if let Some(transition) = surface.transition.as_mut() {
            if transition.started_at.elapsed() >= transition.duration {
                surface.finish(&self.shm);
            } else {
                transition.draw(
                    &surface.layer,
                    surface.size,
                    surface.viewport.as_ref(),
                    &self.qh,
                );
                surface.frame_pending = true;
                if transition.last_attached.is_some() {
                    surface.resident = None;
                }
            }
        }
        true
    }

    pub fn finish_expired_wallpaper_transitions(&mut self) -> Option<Duration> {
        let mut next = None;
        for surface in self.wallpapers.surfaces.values_mut() {
            if let Some(transition) = &surface.transition {
                let remaining = transition
                    .duration
                    .saturating_sub(transition.started_at.elapsed());
                if remaining.is_zero() {
                    surface.finish(&self.shm);
                } else {
                    next = Some(next.map_or(remaining, |d: Duration| d.min(remaining)));
                }
            }
        }
        next
    }
}

impl WallpaperSurface {
    fn replace(
        &mut self,
        shm: &Shm,
        qh: &QueueHandle<UiState>,
        pixels: Vec<u8>,
        config: &WallpaperConfig,
        origin: Option<(f32, f32)>,
    ) {
        let interrupted = self.transition.take();
        let duration = Duration::from_millis(config.duration_ms);
        if duration.is_zero() || config.transition == WallpaperTransition::None {
            drop(interrupted);
            self.present_final(shm, &pixels);
            drop(pixels);
            trim_glibc_heap();
            return;
        }
        let replacing_effect = interrupted.is_some();
        let from = interrupted.map(Transition::into_snapshot).or_else(|| {
            self.resident
                .as_mut()
                .map(|frame| frame.snapshot(self.size))
        });
        if replacing_effect {
            trim_glibc_heap();
        }
        let make_slots = || {
            let mut pool = SlotPool::new(pixels.len().next_multiple_of(64) * 2, shm).ok()?;
            let (width, height) = self.size;
            let (a, _) = pool
                .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)
                .ok()?;
            let (b, _) = pool
                .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)
                .ok()?;
            Some((pool, [a, b]))
        };
        let Some((from, (pool, slots))) =
            from.and_then(|from| make_slots().map(|slots| (from, slots)))
        else {
            self.present_final(shm, &pixels);
            drop(pixels);
            trim_glibc_heap();
            return;
        };
        let (width, height) = self.size;
        self.transition = Some(Transition {
            started_at: Instant::now(),
            duration,
            easing: config.easing,
            renderer: TransitionRenderer::new(
                config.transition,
                width as u32,
                height as u32,
                config.angle_deg,
                origin,
            ),
            from,
            to: pixels,
            pool,
            slots,
            last_attached: None,
        });
        if !self.frame_pending {
            request_frame(&self.layer, qh);
            self.frame_pending = true;
        }
    }

    fn finish(&mut self, shm: &Shm) {
        if let Some(transition) = self.transition.take() {
            self.present_final(shm, &transition.to);
            drop(transition);
            trim_glibc_heap();
        }
    }

    fn present_final(&mut self, shm: &Shm, pixels: &[u8]) {
        let (size, pixels) = final_frame_data(self.size, pixels, self.viewport.is_some());
        let destination = if size == self.size {
            (-1, -1)
        } else {
            self.size
        };
        if let Some(frame) = Frame::new(shm, size, pixels) {
            let viewport = self.viewport.as_ref().map(|vp| (vp, destination));
            if submit(&self.layer, size, &frame.buffer, viewport, None) {
                self.resident = Some(frame);
            }
        }
    }
}

fn final_frame_data(size: (i32, i32), pixels: &[u8], can_scale: bool) -> ((i32, i32), &[u8]) {
    if can_scale {
        let (words, _) = pixels.as_chunks::<4>();
        if let Some((first, rest)) = words.split_first() {
            if rest.iter().all(|pixel| pixel == first) {
                return ((1, 1), first);
            }
        }
    }
    (size, pixels)
}

fn request_frame(layer: &LayerSurface, qh: &QueueHandle<UiState>) {
    let surface = layer.wl_surface();
    surface.frame(qh, surface.clone());
    surface.commit();
}

fn submit(
    layer: &LayerSurface,
    size: (i32, i32),
    buffer: &Buffer,
    viewport: Option<(&WpViewport, (i32, i32))>,
    next: Option<&QueueHandle<UiState>>,
) -> bool {
    let surface = layer.wl_surface();
    if buffer.attach_to(surface).is_err() {
        return false;
    }
    if let Some((viewport, destination)) = viewport {
        viewport.set_destination(destination.0, destination.1);
    }
    surface.damage_buffer(0, 0, size.0, size.1);
    if let Some(qh) = next {
        surface.frame(qh, surface.clone());
    }
    surface.commit();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_uniform_wallpaper_needs_one_pixel_instead_of_an_output_sized_slot() {
        let color = [230, 25, 25, 255];
        let size = (1920, 1080);
        let mut pixels = color.repeat((size.0 * size.1) as usize);
        let (resident, compact) = final_frame_data(size, &pixels, true);
        assert_eq!((resident, compact), ((1, 1), color.as_slice()));
        assert_eq!(compact.repeat((size.0 * size.1) as usize), pixels);
        assert_eq!(
            final_frame_data(size, &pixels, false),
            (size, pixels.as_slice())
        );
        pixels[0] = 0;
        assert_eq!(
            final_frame_data(size, &pixels, true),
            (size, pixels.as_slice())
        );
    }

    #[test]
    fn interrupted_frame_reuses_source_allocation_and_ignores_slot_padding() {
        let mut source = Vec::from([1, 2, 3, 4]);
        let allocation = source.as_ptr();
        copy_interrupted_frame(&mut source, &[22, 33, 44, 255, 0, 0, 0, 0]);
        assert_eq!(source, [22, 33, 44, 255]);
        assert_eq!(source.as_ptr(), allocation);
    }
}
