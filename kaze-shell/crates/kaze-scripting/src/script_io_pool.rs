use crate::{
    plugin_source_paths::read_bounded_file,
    script_worker_pool::{PoolError, ScriptWorkerPool},
};
use std::{
    io,
    path::PathBuf,
    sync::{mpsc, Arc},
};

#[derive(Clone)]
pub struct ScriptIoPool {
    workers: Arc<ScriptWorkerPool<()>>,
}

impl ScriptIoPool {
    pub fn new(workers: usize, capacity_per_worker: usize) -> io::Result<Self> {
        Ok(Self {
            workers: Arc::new(ScriptWorkerPool::new(workers, capacity_per_worker, || ())?),
        })
    }
    pub fn schedule(&self, job: impl FnOnce() + Send + 'static) -> Result<(), PoolError> {
        self.workers.lane().submit(|_| job())
    }
    pub fn submit<R: Send + 'static>(
        &self,
        job: impl FnOnce() -> R + Send + 'static,
    ) -> Result<mpsc::Receiver<R>, PoolError> {
        let (send, recv) = mpsc::sync_channel(1);
        self.schedule(move || {
            let _ = send.send(job());
        })?;
        Ok(recv)
    }
    pub fn stream_lines(
        &self,
        command: String,
        cancellation: Arc<kaze_system::process::Cancellation>,
        mut on_line: impl FnMut(Vec<u8>) + Send + 'static,
        on_done: impl FnOnce() + Send + 'static,
    ) -> Result<(), PoolError> {
        use kaze_system::process::{self, OutputStream, RunOptions};
        self.schedule(move || {
            let mut line = Vec::new();
            let mut skip = false;
            let _ = process::run_streaming(
                &["/bin/sh", "-c", &command],
                &RunOptions {
                    cancel: Some(&cancellation),
                    max_output_bytes: 0,
                    ..RunOptions::default()
                },
                |stream, bytes| {
                    if !matches!(stream, OutputStream::Stdout) {
                        return;
                    }
                    for chunk in bytes.split_inclusive(|&byte| byte == b'\n') {
                        let complete = chunk.last() == Some(&b'\n');
                        let content = if complete {
                            &chunk[..chunk.len() - 1]
                        } else {
                            chunk
                        };
                        if !skip {
                            if line.len() + content.len() > 65536 {
                                line.clear();
                                skip = true;
                            } else {
                                line.extend_from_slice(content);
                            }
                        }
                        if complete {
                            if !skip {
                                if line.last() == Some(&b'\r') {
                                    line.pop();
                                }
                                on_line(std::mem::take(&mut line));
                            }
                            skip = false;
                        }
                    }
                },
            );
            if !skip && !line.is_empty() {
                on_line(line);
            }
            on_done();
        })
    }

    pub fn read(
        &self,
        path: PathBuf,
        limit: usize,
    ) -> Result<mpsc::Receiver<io::Result<Vec<u8>>>, PoolError> {
        self.submit(move || read_bounded_file(&path, limit))
    }
}
