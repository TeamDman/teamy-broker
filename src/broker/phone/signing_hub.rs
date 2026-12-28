use super::pending_signing::PendingSigning;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SigningContext;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// Coordinates at most one live `sign-artifact-v1` request per phone controller.
#[derive(Debug, Default)]
pub struct SigningHub {
    current: Mutex<Option<Arc<PendingSigning>>>,
}

impl SigningHub {
    /// Start a new bounded `sign-artifact-v1` approval request if none is currently active.
    ///
    /// # Errors
    /// Rejects conflicting simultaneous signing approval requests or invalid clock state.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn begin(
        &self,
        generation: String,
        context: SigningContext,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Arc<PendingSigning>> {
        let mut current = self.current.lock().expect("signing hub lock");
        eyre::ensure!(
            current.as_ref().is_none_or(|pending| pending.is_resolved()),
            "phone signing request already active"
        );
        let pending = Arc::new(PendingSigning::new(generation, context, cancel)?);
        *current = Some(Arc::clone(&pending));
        Ok(pending)
    }

    /// Return the current unresolved `sign-artifact-v1` snapshot for the phone poll loop.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn snapshot(&self) -> Option<SharedPreviewSnapshot> {
        let current = self.current.lock().expect("signing hub lock");
        current
            .as_ref()
            .filter(|pending| !pending.is_resolved())
            .map(|pending| pending.snapshot())
    }

    /// Look up the active unresolved signing approval request matching `id`.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn active(&self, id: &str) -> Option<Arc<PendingSigning>> {
        let current = self.current.lock().expect("signing hub lock");
        current
            .as_ref()
            .filter(|pending| pending.request_id() == id && !pending.is_resolved())
            .cloned()
    }

    /// Cancel any active signing approval request (called on phone revocation).
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn cancel_current(&self) {
        if let Some(pending) = self.current.lock().expect("signing hub lock").as_ref() {
            pending.invalidate();
        }
    }
}
