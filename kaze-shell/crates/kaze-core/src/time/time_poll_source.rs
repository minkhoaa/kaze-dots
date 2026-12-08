use super::time_service::TimeService;
use crate::core::poll_source::{PollFd, PollSource};

pub struct TimePollSource<'a>(pub &'a mut TimeService);

impl PollSource for TimePollSource<'_> {
    fn poll_timeout_ms(&self) -> i32 {
        self.0.poll_timeout_ms()
    }

    fn dispatch(&mut self, _: &[PollFd], _: usize) {
        self.0.tick();
    }

    fn append_poll_fds(&mut self, _: &mut Vec<PollFd>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::time_service::Precision;

    #[test]
    fn contributes_a_timeout_and_leaves_other_sources_descriptors_alone() {
        let mut service = TimeService::new();
        service.set_precision_provider(Some(Box::new(|| Precision::Second)));
        let mut source = TimePollSource(&mut service);
        let mut fds = vec![crate::core::poll_source::readable(-1)];
        let start = source.add_poll_fds(&mut fds);
        assert_eq!(start, 1);
        assert_eq!(fds.len(), 1);
        assert!((1..=1000).contains(&source.poll_timeout_ms()));
        source.dispatch(&fds, start);
    }
}
