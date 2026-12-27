use super::pending_cosign::PendingCosign;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SignedUpdateManifest;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// Coordinates at most one live `update-cosign-v1` request per phone controller.
#[derive(Debug, Default)]
pub struct CosignHub {
    current: Mutex<Option<Arc<PendingCosign>>>,
}

impl CosignHub {
    /// Start a new 60-second update co-sign request if none is currently active.
    ///
    /// # Errors
    /// Rejects invalid manifests or conflicting simultaneous co-sign requests.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn begin(
        &self,
        generation: String,
        manifest: SignedUpdateManifest,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Arc<PendingCosign>> {
        let mut current = self.current.lock().expect("cosign hub lock");
        eyre::ensure!(
            current
                .as_ref()
                .is_none_or(|pending| pending.outcome().is_some()),
            "phone co-sign request already active"
        );
        let pending = Arc::new(PendingCosign::new(generation, manifest, cancel)?);
        *current = Some(Arc::clone(&pending));
        Ok(pending)
    }

    /// Return the current unresolved `update-cosign-v1` snapshot for the phone poll loop.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn snapshot(&self) -> Option<SharedPreviewSnapshot> {
        let current = self.current.lock().expect("cosign hub lock");
        current
            .as_ref()
            .filter(|pending| pending.outcome().is_none())
            .map(|pending| pending.snapshot())
    }

    /// Look up the active unresolved co-sign request matching `id`.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn active(&self, id: &str) -> Option<Arc<PendingCosign>> {
        let current = self.current.lock().expect("cosign hub lock");
        current
            .as_ref()
            .filter(|pending| pending.request_id() == id && pending.outcome().is_none())
            .cloned()
    }

    /// Cancel any active co-sign request (called on phone revocation).
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn cancel_current(&self) {
        if let Some(pending) = self.current.lock().expect("cosign hub lock").as_ref() {
            pending.invalidate();
        }
    }
}
