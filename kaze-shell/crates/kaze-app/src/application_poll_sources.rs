use kaze_core::core::poll_source::PollSource;
use kaze_core::core::timer_manager::TimerManager;

use crate::deferred_call_poll_source::DeferredCallPollSource;
use crate::timer_poll_source::TimerPollSource;

pub fn collect_poll_sources() -> Vec<Box<dyn PollSource>> {
    vec![
        Box::new(DeferredCallPollSource::new()),
        Box::new(TimerPollSource::new(TimerManager::instance())),
    ]
}

#[cfg(test)]
mod tests {
    use super::collect_poll_sources;
    use kaze_core::core::poll_source::PollFd;

    #[test]
    fn collected_sources_dispatch_without_readiness() {
        let mut sources = collect_poll_sources();
        assert_eq!(sources.len(), 2);
        for source in &mut sources {
            source.dispatch(&[] as &[PollFd], 0);
        }
    }
}
