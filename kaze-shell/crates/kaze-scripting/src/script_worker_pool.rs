use std::{
    io,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
};

pub type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PoolError {
    #[error("script worker queue is full")]
    Full,
    #[error("script worker pool has stopped")]
    Closed,
}

pub struct WorkerLane<S> {
    send: mpsc::Sender<(Job<S>, bool)>,
    queued: Arc<AtomicUsize>,
    capacity: usize,
}

impl<S> Clone for WorkerLane<S> {
    fn clone(&self) -> Self {
        Self {
            send: self.send.clone(),
            queued: Arc::clone(&self.queued),
            capacity: self.capacity,
        }
    }
}

impl<S> WorkerLane<S> {
    pub fn submit(&self, job: impl FnOnce(&mut S) + Send + 'static) -> Result<(), PoolError> {
        let mut count = self.queued.load(Ordering::Acquire);
        loop {
            if count >= self.capacity {
                return Err(PoolError::Full);
            }
            match self.queued.compare_exchange_weak(
                count,
                count + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => count = actual,
            }
        }
        self.send.send((Box::new(job), true)).map_err(|_| {
            self.queued.fetch_sub(1, Ordering::AcqRel);
            PoolError::Closed
        })
    }
    pub(crate) fn control(
        &self,
        job: impl FnOnce(&mut S) + Send + 'static,
    ) -> Result<(), PoolError> {
        self.send
            .send((Box::new(job), false))
            .map_err(|_| PoolError::Closed)
    }
}

pub struct ScriptWorkerPool<S> {
    workers: Vec<WorkerLane<S>>,
    next: AtomicUsize,
}

impl<S: 'static> ScriptWorkerPool<S> {
    pub fn new(
        count: usize,
        capacity: usize,
        initialize: impl Fn() -> S + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if count == 0 || capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "worker count and capacity must be positive",
            ));
        }
        let mut pool = Self {
            workers: Vec::new(),
            next: AtomicUsize::new(0),
        };
        let initialize = Arc::new(initialize);
        for i in 0..count {
            let (send, recv) = mpsc::channel::<(Job<S>, bool)>();
            let queued = Arc::new(AtomicUsize::new(0));
            let thread_queued = Arc::clone(&queued);
            let init = Arc::clone(&initialize);
            thread::Builder::new()
                .name(format!("kaze-script-{i}"))
                .spawn(move || {
                    let mut state = init();
                    while let Ok((job, bounded)) = recv.recv() {
                        if bounded {
                            thread_queued.fetch_sub(1, Ordering::AcqRel);
                        }
                        let _ = catch_unwind(AssertUnwindSafe(|| job(&mut state)));
                    }
                })?;
            pool.workers.push(WorkerLane {
                send,
                queued,
                capacity,
            });
        }
        Ok(pool)
    }
    pub fn lane(&self) -> WorkerLane<S> {
        self.workers[self.next.fetch_add(1, Ordering::Relaxed) % self.workers.len()].clone()
    }
}
