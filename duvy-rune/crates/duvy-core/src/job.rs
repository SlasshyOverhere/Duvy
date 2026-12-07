//! One-shot background results.

use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// A background result the UI polls each frame.
pub struct Job<T> {
    rx: oneshot::Receiver<Result<T, String>>,
    handle: JoinHandle<()>,
}

impl<T> Job<T> {
    pub(crate) fn new(rx: oneshot::Receiver<Result<T, String>>, handle: JoinHandle<()>) -> Self {
        Self { rx, handle }
    }

    /// The result if the work finished, `None` while it is still running.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(oneshot::error::TryRecvError::Empty) => None,
            Err(oneshot::error::TryRecvError::Closed) => {
                Some(Err("the background task ended without a result".into()))
            }
        }
    }

    /// Block until the result is in. Tests and headless callers only, never
    /// from inside an async runtime.
    pub fn wait(self) -> Result<T, String> {
        self.rx
            .blocking_recv()
            .unwrap_or_else(|_| Err("the background task ended without a result".into()))
    }

    pub fn abort(&self) {
        self.handle.abort();
    }
}
