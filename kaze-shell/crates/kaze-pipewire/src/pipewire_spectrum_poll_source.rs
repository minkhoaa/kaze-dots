use crate::pipewire_context::{Context, Stream, StreamData, StreamSpec};
use crate::pipewire_error::PipeWireError;
use crate::pipewire_poll_source::Backoff;
use crate::pipewire_spectrum::{PipeWireSpectrum, SpectrumConfig};
use std::cell::RefCell;
use std::ffi::CString;
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(5);

struct Capture {
    analyzer: Rc<RefCell<PipeWireSpectrum>>,
    failed: bool,
    started: bool,
}

impl StreamData for Capture {
    fn state(&mut self, state: i32) {
        self.started |= state == 3;
        self.failed = state <= 0;
    }

    fn capture(&mut self, samples: &[f32], channels: usize, rate: u32) {
        if let Ok(mut analyzer) = self.analyzer.try_borrow_mut() {
            analyzer.feed_interleaved(samples, channels, rate);
        }
    }

    fn play(&mut self, _: &mut [MaybeUninit<f32>]) -> usize {
        0
    }

    fn drained(&mut self) {
        self.failed = true;
    }
}

#[derive(Default)]
pub struct SpectrumPollSource {
    stream: Option<Stream<Capture>>,
    analyzer: Rc<RefCell<PipeWireSpectrum>>,
    target: Option<(u32, String)>,
    due: Option<Instant>,
    start_deadline: Option<Instant>,
    retry: Backoff,
    changed: Vec<u64>,
}

impl SpectrumPollSource {
    pub fn configure(&mut self, config: SpectrumConfig) {
        self.analyzer.borrow_mut().configure(config);
        self.due = None;
    }

    pub fn listen(&mut self, id: u64, bands: usize) {
        self.analyzer.borrow_mut().listen(id, bands);
    }

    pub fn unlisten(&mut self, id: u64) {
        self.analyzer.borrow_mut().unlisten(id);
        if !self.analyzer.borrow().has_listeners() {
            self.disconnect();
        }
    }

    pub fn levels(&self, id: u64) -> Option<Vec<f32>> {
        self.analyzer.borrow().values(id).map(<[f32]>::to_vec)
    }

    pub fn has_listeners(&self) -> bool {
        self.analyzer.borrow().has_listeners()
    }

    pub(crate) fn disconnect(&mut self) {
        self.stream = None;
        self.target = None;
        self.due = None;
        self.start_deadline = None;
        self.retry = Backoff::default();
        self.changed.extend(self.analyzer.borrow_mut().reset());
    }

    pub(crate) fn sync(
        &mut self,
        context: Option<&Rc<Context>>,
        target: Option<(u32, &str)>,
        now: Instant,
    ) -> Result<(), PipeWireError> {
        let (Some(context), Some(target)) = (
            context,
            target.filter(|_| self.analyzer.borrow().has_listeners()),
        ) else {
            if self.target.is_some() {
                self.disconnect();
            }
            return Ok(());
        };
        if self.target.as_ref().map(|(id, name)| (*id, name.as_str())) != Some(target) {
            self.disconnect();
            self.target = Some((target.0, target.1.to_owned()));
        }
        if let Some(stream) = &self.stream {
            let (failed, started) = {
                let state = stream.data().borrow();
                (state.failed, state.started)
            };
            if started {
                self.start_deadline = None;
                self.retry = Backoff::default();
            }
            if failed || self.start_deadline.is_some_and(|deadline| now >= deadline) {
                self.stream = None;
                self.start_deadline = None;
                self.due = None;
                self.changed.extend(self.analyzer.borrow_mut().reset());
                self.retry.schedule(now);
            }
        }
        if self.stream.is_none() && self.retry.due(now) {
            let name = CString::new(target.1).map_err(|_| PipeWireError::Argument)?;
            let spec = StreamSpec {
                name: c"kaze-spectrum",
                target: Some(&name),
                rate: 0,
                channels: 0,
            };
            let data = Capture {
                analyzer: Rc::clone(&self.analyzer),
                failed: false,
                started: false,
            };
            match Stream::create(Rc::clone(context), spec, data) {
                Ok(stream) => {
                    self.stream = Some(stream);
                    self.start_deadline = Some(now + START_TIMEOUT);
                    self.retry.deadline = None;
                }
                Err(error) => {
                    self.retry.schedule(now);
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn deadline(&self, now: Instant) -> Option<Instant> {
        let frame = self
            .analyzer
            .borrow()
            .wants_frame()
            .then_some(self.due.unwrap_or(now));
        frame
            .into_iter()
            .chain(self.start_deadline)
            .chain(self.retry.deadline)
            .min()
    }

    pub(crate) fn frame(&mut self, now: Instant) -> Vec<u64> {
        let mut analyzer = self.analyzer.borrow_mut();
        if analyzer.wants_frame() && self.due.is_none_or(|due| now >= due) {
            self.changed.extend(analyzer.frame());
            self.due = analyzer
                .wants_frame()
                .then(|| now + analyzer.frame_interval());
        }
        let mut events = std::mem::take(&mut self.changed);
        events.sort_unstable();
        events.dedup();
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_poll_source_is_lazy_and_cleans_up_on_unlisten() {
        let mut source = SpectrumPollSource::default();
        let now = Instant::now();
        assert!(!source.has_listeners());
        assert!(source.deadline(now).is_none());
        source.listen(1, 16);
        assert!(source.has_listeners());
        assert_eq!(source.levels(1).map(|v| v.len()), Some(16));
        source.unlisten(1);
        assert!(!source.has_listeners());
        assert!(source.levels(1).is_none());
        assert!(source.deadline(now).is_none());
    }

    #[test]
    fn capture_callback_does_not_panic_when_analyzer_is_borrowed() {
        let analyzer = Rc::new(RefCell::new(PipeWireSpectrum::default()));
        let mut capture = Capture {
            analyzer: Rc::clone(&analyzer),
            failed: false,
            started: false,
        };
        let _guard = analyzer.borrow_mut();
        capture.capture(&[0.25, -0.25, 0.5, -0.5], 2, 48_000);
    }
}
