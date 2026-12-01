use super::Daemon;
use calloop::channel::Sender;
use kaze_core::{trim_glibc_heap, AppState, Color, ResolvedPalette, SystemEvent};
use kaze_ext_wallpaper::{
    default_wallpaper_dir, list_wallpapers, load_wallpaper_job_with_seed, prepare_overview,
    OverviewBackdrop, WallpaperFrame, WallpaperOutput,
};
use kaze_ipc::IpcResponse;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SLIDESHOW_TIMER: &str = "wallpaper:slideshow";
const TRANSITION_TIMER: &str = "wallpaper:transition";

struct Loaded {
    palette: Option<ResolvedPalette>,
    seed: Option<Color>,
    frames: Vec<WallpaperFrame>,
    overview: Vec<Option<OverviewBackdrop>>,
}

pub(super) struct WallpaperResult {
    path: PathBuf,
    hook_depth: u32,
    generation: u64,
    slideshow: bool,
    payload: Result<Loaded, String>,
}

struct WallpaperRequest {
    generation: u64,
    path: PathBuf,
    hook_depth: u32,
    layout: Vec<WallpaperOutput>,
    targets: Vec<String>,
    slideshow: bool,
    extract_palette: bool,
}

#[derive(Default)]
pub(super) struct WallpaperJobs {
    generation: u64,
    in_flight: Option<PathBuf>,
    queued: Option<WallpaperRequest>,
    slideshow_deadline: Option<Instant>,
    slideshow_clocks: BTreeMap<String, SlideClock>,
    slideshow_last_attempt: Option<PathBuf>,
}

enum SlideClock {
    Running(Instant),
    Paused(Duration),
}

impl WallpaperJobs {
    pub(super) fn latest_path(&self) -> Option<&PathBuf> {
        self.queued
            .as_ref()
            .map(|job| &job.path)
            .or(self.in_flight.as_ref())
    }
}

impl Daemon {
    pub(super) fn request_wallpaper(
        &mut self,
        path: PathBuf,
        outputs: Vec<(String, u32, u32)>,
        extract_palette: bool,
    ) {
        self.queue_wallpaper(path, outputs, extract_palette, false);
    }

    fn queue_wallpaper(
        &mut self,
        path: PathBuf,
        outputs: Vec<(String, u32, u32)>,
        extract_palette: bool,
        slideshow: bool,
    ) {
        if outputs.is_empty() {
            return;
        }
        let layout_outputs = if slideshow
            && self.state.config.wallpaper.fill_mode == kaze_core::config::WallpaperFillMode::Span
        {
            self.wallpaper_outputs(false)
        } else {
            outputs.clone()
        };
        let layout = layout_outputs
            .into_iter()
            .filter_map(|(name, width, height)| {
                let output = self.state.outputs.get(&name)?;
                (name != "kaze-share").then_some(WallpaperOutput {
                    name,
                    width,
                    height,
                    x: output.x,
                    y: output.y,
                })
            })
            .collect();
        self.wallpaper_jobs.generation = self.wallpaper_jobs.generation.wrapping_add(1);
        self.wallpaper_jobs.queued = Some(WallpaperRequest {
            generation: self.wallpaper_jobs.generation,
            hook_depth: self.hook_depth,
            extract_palette: extract_palette
                || self
                    .state
                    .config
                    .theme
                    .palette
                    .eq_ignore_ascii_case("dynamic")
                || path.to_string_lossy().starts_with("color:"),
            path,
            layout,
            targets: outputs.into_iter().map(|(name, _, _)| name).collect(),
            slideshow,
        });
        self.start_wallpaper_job();
    }

    pub(super) fn wallpaper_outputs(&self, slideshow: bool) -> Vec<(String, u32, u32)> {
        self.state
            .outputs
            .values()
            .filter(|o| o.name != "kaze-share" && o.width > 0 && o.height > 0)
            .filter(|o| {
                !slideshow
                    || !self.state.config.wallpaper.pause_on_fullscreen
                    || !self.state.fullscreen_outputs.contains(&o.name)
            })
            .map(|o| (o.name.clone(), o.width as u32, o.height as u32))
            .collect()
    }

    fn start_wallpaper_job(&mut self) {
        if self.wallpaper_jobs.in_flight.is_some() {
            return;
        }
        let Some(job) = self.wallpaper_jobs.queued.take() else {
            return;
        };
        let fill = self.state.config.wallpaper.fill_mode;
        let background = Color::from_hex_or(
            &self.state.config.wallpaper.fill_background,
            Color::rgba(0, 0, 0, 255),
        );
        let tx = self.wallpaper_tx.clone();
        let path = job.path.clone();
        match std::thread::Builder::new()
            .name("kaze-wallpaper".into())
            .spawn(move || decode(job, tx, fill, background))
        {
            Ok(_) => self.wallpaper_jobs.in_flight = Some(path),
            Err(err) => self.dispatch_system_event(SystemEvent::WallpaperFailed {
                error: format!("could not start wallpaper decoder: {err}"),
            }),
        }
    }

    pub(super) fn accept_wallpaper_result(&mut self, result: WallpaperResult) {
        self.wallpaper_jobs.in_flight = None;
        if self.wallpaper_jobs.generation == result.generation {
            match result.payload {
                Ok(Loaded {
                    palette,
                    seed,
                    frames,
                    overview,
                }) => {
                    let mut uploaded = Vec::with_capacity(frames.len());
                    for ((name, w, h, pixels), backdrop) in frames.into_iter().zip(overview) {
                        if !self.state.outputs.contains_key(&name)
                            || (result.slideshow
                                && self.state.config.wallpaper.pause_on_fullscreen
                                && self.state.fullscreen_outputs.contains(&name))
                        {
                            continue;
                        }
                        self.ui.set_wallpaper_buffer(
                            &name,
                            w,
                            h,
                            pixels,
                            backdrop,
                            &self.state.config.wallpaper,
                        );
                        uploaded.push((name, w, h, Vec::new()));
                    }
                    trim_glibc_heap();
                    self.finish_wallpaper_transitions();
                    if !result.slideshow || !uploaded.is_empty() {
                        let previous_seed = self.state.wallpaper_design_seed;
                        if seed.is_some()
                            || self.state.wallpaper_path.as_ref() != Some(&result.path)
                        {
                            self.state.wallpaper_design_seed = seed;
                        }
                        let seed_changed_without_palette =
                            palette.is_none() && previous_seed != self.state.wallpaper_design_seed;
                        if seed_changed_without_palette {
                            self.state.refresh_design();
                        }
                        self.with_hook_depth(result.hook_depth, |daemon| {
                            daemon.dispatch_system_event(SystemEvent::WallpaperReady {
                                path: result.path,
                                palette: palette.map(Box::new),
                                buffers: uploaded,
                            });
                            if seed_changed_without_palette {
                                daemon.dispatch_system_event(SystemEvent::ThemeChanged(
                                    daemon.state.theme_mode,
                                ));
                            }
                        });
                    }
                }
                Err(error) => self.dispatch_system_event(SystemEvent::WallpaperFailed { error }),
            }
        } else {
            drop(result);
            trim_glibc_heap();
        }
        self.start_wallpaper_job();
    }

    pub(super) fn clear_wallpapers(&mut self) {
        self.wallpaper_jobs.generation = self.wallpaper_jobs.generation.wrapping_add(1);
        self.wallpaper_jobs.queued = None;
        self.wallpaper_jobs.slideshow_last_attempt = None;
        if let Some(responder) = self.pending_wallpaper_set.take() {
            responder.send(&IpcResponse::err("wallpaper cleared"));
        }
        self.cancel_named_timer(TRANSITION_TIMER);
        self.ui.clear_wallpapers();
        let _ = self.wayland_conn.flush();
        let seed_cleared = self.state.wallpaper_design_seed.take().is_some();
        if restore_palette_after_wallpaper_clear(&mut self.state) || seed_cleared {
            self.state.refresh_design();
            self.dispatch_system_event(SystemEvent::ThemeChanged(self.state.theme_mode));
        }
    }

    pub(super) fn set_overview_backdrop(&mut self, show: bool) {
        self.ui.set_overview_backdrop(show);
        let _ = self.wayland_conn.flush();
    }

    fn finish_wallpaper_transitions(&mut self) {
        if let Some(wait) = self.ui.finish_expired_wallpaper_transitions() {
            self.schedule_named_timer(TRANSITION_TIMER.into(), wait);
        } else {
            self.cancel_named_timer(TRANSITION_TIMER);
        }
        let _ = self.wayland_conn.flush();
    }

    pub(super) fn wallpaper_timer(&mut self, id: &str) {
        match id {
            TRANSITION_TIMER => self.finish_wallpaper_transitions(),
            SLIDESHOW_TIMER => self.advance_wallpaper_slideshow(),
            _ => {}
        }
    }

    fn advance_wallpaper_slideshow(&mut self) {
        self.wallpaper_jobs.slideshow_deadline = None;
        let now = Instant::now();
        let interval = self.slideshow_interval();
        let mut outputs = self.wallpaper_outputs(true);
        outputs.retain(|(name, _, _)| {
            let Some(SlideClock::Running(deadline)) =
                self.wallpaper_jobs.slideshow_clocks.get_mut(name)
            else {
                return false;
            };
            if *deadline > now {
                return false;
            }
            *deadline = now + interval;
            true
        });
        if !outputs.is_empty() && self.wallpaper_jobs.latest_path().is_none() {
            let directory = self
                .state
                .config
                .wallpaper
                .directory
                .clone()
                .or_else(default_wallpaper_dir);
            if let Some(directory) = directory {
                let files = list_wallpapers(&directory);
                if !files.is_empty() {
                    let previous = self
                        .wallpaper_jobs
                        .slideshow_last_attempt
                        .as_ref()
                        .or(self.state.wallpaper_path.as_ref());
                    let index = files
                        .iter()
                        .position(|p| Some(p) == previous)
                        .map_or(0, |index| (index + 1) % files.len());
                    let path = files[index].clone();
                    self.wallpaper_jobs.slideshow_last_attempt = Some(path.clone());
                    self.queue_wallpaper(
                        path,
                        outputs,
                        self.state.config.wallpaper.dynamic_palette,
                        true,
                    );
                }
            }
        }
        self.sync_wallpaper_slideshow();
    }

    fn slideshow_interval(&self) -> Duration {
        Duration::from_secs(self.state.config.wallpaper.interval_secs.min(365 * 86400))
    }

    pub(super) fn reset_wallpaper_slideshow(&mut self) {
        self.cancel_named_timer(SLIDESHOW_TIMER);
        self.wallpaper_jobs.slideshow_deadline = None;
        self.wallpaper_jobs.slideshow_clocks.clear();
        self.wallpaper_jobs.slideshow_last_attempt = None;
        self.sync_wallpaper_slideshow();
    }

    pub(super) fn sync_wallpaper_slideshow(&mut self) {
        let config = &self.state.config.wallpaper;
        if !config.enabled || config.interval_secs == 0 {
            return;
        }
        let now = Instant::now();
        let interval = self.slideshow_interval();
        let clocks = &mut self.wallpaper_jobs.slideshow_clocks;
        clocks.retain(|output, _| self.state.outputs.contains_key(output));
        let mut next = None;
        for output in self
            .state
            .outputs
            .values()
            .filter(|o| o.name != "kaze-share" && o.width > 0 && o.height > 0)
        {
            let paused =
                config.pause_on_fullscreen && self.state.fullscreen_outputs.contains(&output.name);
            let clock = clocks
                .entry(output.name.clone())
                .or_insert(SlideClock::Paused(interval));
            match (&*clock, paused) {
                (SlideClock::Running(deadline), true) => {
                    *clock = SlideClock::Paused(deadline.saturating_duration_since(now));
                }
                (SlideClock::Paused(remaining), false) => {
                    *clock = SlideClock::Running(now + *remaining);
                }
                _ => {}
            }
            if let SlideClock::Running(deadline) = clock {
                next = Some(next.map_or(*deadline, |current: Instant| current.min(*deadline)));
            }
        }
        if self.wallpaper_jobs.slideshow_deadline != next {
            self.wallpaper_jobs.slideshow_deadline = next;
            if let Some(next) = next {
                self.schedule_named_timer(
                    SLIDESHOW_TIMER.into(),
                    next.saturating_duration_since(now),
                );
            } else {
                self.cancel_named_timer(SLIDESHOW_TIMER);
            }
        }
    }
}

fn decode(
    job: WallpaperRequest,
    tx: Sender<WallpaperResult>,
    fill: kaze_core::config::WallpaperFillMode,
    background: Color,
) {
    let payload = load_wallpaper_job_with_seed(
        &job.path,
        &job.layout,
        job.extract_palette,
        fill,
        background,
    )
    .map(|mut loaded| {
        loaded
            .frames
            .retain(|(name, ..)| job.targets.contains(name));
        let overview = loaded
            .frames
            .iter()
            .map(|(_, w, h, pixels)| prepare_overview(*w, *h, pixels))
            .collect();
        Loaded {
            palette: loaded.palette,
            seed: loaded.seed,
            frames: loaded.frames,
            overview,
        }
    });
    let _ = tx.send(WallpaperResult {
        path: job.path,
        hook_depth: job.hook_depth,
        generation: job.generation,
        slideshow: job.slideshow,
        payload,
    });
    trim_glibc_heap();
}

fn restore_palette_after_wallpaper_clear(state: &mut AppState) -> bool {
    if state.config.theme.palette.eq_ignore_ascii_case("dynamic") {
        return false;
    }
    let configured = ResolvedPalette::load(
        &state.config.theme.palette,
        state.config.theme.palettes_dir.as_deref(),
    );
    if state.palette == configured {
        return false;
    }
    state.palette = configured;
    true
}

#[cfg(test)]
mod tests {
    use super::restore_palette_after_wallpaper_clear;
    use kaze_core::{AppState, Config, ResolvedPalette};

    #[test]
    fn clear_wallpaper_restores_static_palette_without_clobbering_dynamic_mode() {
        let mut cfg = Config::default();
        cfg.theme.palette = "Kanagawa".into();
        let expected = ResolvedPalette::load("Kanagawa", None);
        let mut state = AppState::new(cfg);
        state.palette = ResolvedPalette::load("Gruvbox", None);
        assert_ne!(state.palette, expected);

        assert!(restore_palette_after_wallpaper_clear(&mut state));
        assert_eq!(state.palette, expected);
        assert!(!restore_palette_after_wallpaper_clear(&mut state));

        let mut dyn_cfg = Config::default();
        dyn_cfg.theme.palette = "dynamic".into();
        let mut dyn_state = AppState::new(dyn_cfg);
        let override_pal = ResolvedPalette::load("Gruvbox", None);
        dyn_state.palette = override_pal.clone();
        assert!(!restore_palette_after_wallpaper_clear(&mut dyn_state));
        assert_eq!(dyn_state.palette, override_pal);
    }
}
