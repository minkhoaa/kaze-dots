use crate::lock_keys_service::LockKeysService;

pub struct LockKeysPollSource<'a> {
    service: &'a mut LockKeysService,
}

impl<'a> LockKeysPollSource<'a> {
    pub fn new(service: &'a mut LockKeysService) -> Self {
        Self { service }
    }

    pub fn poll_timeout_ms(&self) -> i32 {
        self.service.poll_timeout_ms()
    }

    pub fn dispatch(&mut self) {
        self.service.dispatch_poll();
    }

    pub fn service(&self) -> &LockKeysService {
        self.service
    }

    pub fn service_mut(&mut self) -> &mut LockKeysService {
        self.service
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegates_poll_timeout_and_dispatch_to_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut service = LockKeysService::new(dir.path());
        let mut source = LockKeysPollSource::new(&mut service);
        assert_eq!(source.poll_timeout_ms(), 0);
        source.dispatch();
        assert!(source.poll_timeout_ms() > 0);
    }
}
