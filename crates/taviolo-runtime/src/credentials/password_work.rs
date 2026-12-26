//! Private bounded expensive work, independent of the SQLite actor.

use super::CredentialError;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use tokio::sync::oneshot;

#[derive(Clone)]
pub(super) struct PasswordWork(Arc<Limit>);
struct Limit {
    maximum: u16,
    active: AtomicU16,
}
struct Slot(Arc<Limit>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}
impl PasswordWork {
    pub(super) fn new(maximum: NonZeroU16) -> Result<Self, CredentialError> {
        if maximum.get() > 16 {
            return Err(CredentialError::InvalidLimit);
        }
        Ok(Self(Arc::new(Limit {
            maximum: maximum.get(),
            active: AtomicU16::new(0),
        })))
    }

    pub(super) async fn execute<T, F>(&self, operation: F) -> Result<T, CredentialError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, CredentialError> + Send + 'static,
    {
        self.0
            .active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.0.maximum).then_some(active + 1)
            })
            .map_err(|_| CredentialError::Busy)?;
        let slot = Slot(Arc::clone(&self.0));
        let (reply, result) = oneshot::channel();
        std::thread::Builder::new()
            .name("taviolo-password".into())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
                    .unwrap_or(Err(CredentialError::PasswordWorkFailed));
                // The operation and its owned secret captures have been dropped.
                // Cancellation of result delivery cannot release expensive work early.
                drop(slot);
                let _ = reply.send(outcome);
            })
            .map_err(|_| CredentialError::PasswordWorkFailed)?;
        result
            .await
            .map_err(|_| CredentialError::PasswordWorkFailed)?
    }
}
