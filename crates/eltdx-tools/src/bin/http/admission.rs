use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::rpc::{Result, RpcError};

#[derive(Clone)]
pub(super) struct BlockingCalls {
    slots: Arc<Semaphore>,
    closing: Arc<AtomicBool>,
    maximum: u16,
}

impl BlockingCalls {
    pub(super) fn new(maximum: u16) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(usize::from(maximum))),
            closing: Arc::new(AtomicBool::new(false)),
            maximum,
        }
    }

    pub(super) fn acquire(&self) -> Result<OwnedSemaphorePermit> {
        if self.closing.load(Ordering::Acquire) {
            return Err(RpcError::busy("eltdx request admission is closing"));
        }
        let permit = Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_| RpcError::busy("maximum concurrent requests reached"))?;
        if self.closing.load(Ordering::Acquire) {
            return Err(RpcError::busy("eltdx request admission is closing"));
        }
        Ok(permit)
    }

    pub(super) async fn run<Output, Work>(&self, work: Work) -> Result<Output>
    where
        Output: Send + 'static,
        Work: FnOnce() -> Result<Output> + Send + 'static,
    {
        let permit = self.acquire()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await
        .map_err(|error| RpcError::internal(format!("{error}")))?
    }

    pub(super) async fn close(&self) -> Result<()> {
        self.closing.store(true, Ordering::Release);
        let _permits = Arc::clone(&self.slots)
            .acquire_many_owned(u32::from(self.maximum))
            .await
            .map_err(|error| RpcError::internal(format!("{error}")))?;
        self.slots.close();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::sync::mpsc;
    use std::time::Duration;

    #[tokio::test]
    async fn cancelled_dispatch_keeps_admission_until_worker_exit() -> Result<()> {
        let calls = BlockingCalls::new(1);
        let worker_calls = calls.clone();
        let (entered, started) = tokio::sync::oneshot::channel();
        let (release, waiting) = mpsc::channel();
        let worker = tokio::spawn(async move {
            worker_calls
                .run(move || {
                    let _ = entered.send(());
                    waiting
                        .recv_timeout(Duration::from_secs(2))
                        .map_err(|error| RpcError::internal(format!("{error}")))?;
                    Ok(())
                })
                .await
        });
        started
            .await
            .map_err(|error| RpcError::internal(format!("{error}")))?;
        worker.abort();
        let _ = worker.await;
        assert_eq!(
            calls.run(|| Ok(())).await.err().map(|error| error.status),
            Some(StatusCode::SERVICE_UNAVAILABLE)
        );
        let draining = calls.close();
        tokio::pin!(draining);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut draining)
                .await
                .is_err()
        );
        release
            .send(())
            .map_err(|error| RpcError::internal(format!("{error}")))?;
        draining.await?;
        assert!(calls.acquire().is_err());
        Ok(())
    }
}
