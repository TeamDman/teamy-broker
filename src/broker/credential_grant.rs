use crate::broker::preferences::UserPreferences;
use crate::protocol::AcquireRequest;
use crate::protocol::SensitivityTier;
use crate::protocol::credential_context::CredentialContext;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
#[derive(Debug)]
pub struct CredentialGrant {
    pub(crate) controller: Weak<super::phone::Controller>,
    pub(crate) generation: String,
    pub(crate) request: AcquireRequest,
    pub(crate) supply: bool,
    pub(crate) synthetic_fixture: bool,
}
impl CredentialGrant {
    #[must_use]
    pub(crate) fn phone_connected(&self) -> bool {
        self.controller
            .upgrade()
            .is_some_and(|controller| controller.is_connected())
    }
    #[must_use]
    pub(crate) fn effective_preferences(&self) -> UserPreferences {
        self.controller
            .upgrade()
            .map_or_else(UserPreferences::load_for_dialog, |controller| {
                controller.effective_preferences()
            })
    }
    pub(crate) fn with_valid<T>(
        &self,
        action: impl FnOnce() -> eyre::Result<T>,
    ) -> eyre::Result<T> {
        self.controller
            .upgrade()
            .ok_or_else(|| eyre::eyre!("relationship unavailable"))?
            .with_generation(&self.generation, action)
    }
    #[cfg(test)]
    pub(crate) fn begin(
        self: &Arc<Self>,
        request: AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Arc<super::shared_preview::SharedPreview>> {
        self.begin_with_context(request, pid, None, None, cancel)
    }

    pub(crate) fn begin_with_context(
        self: &Arc<Self>,
        request: AcquireRequest,
        pid: u32,
        caller_chain: Option<String>,
        display_label: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Arc<super::shared_preview::SharedPreview>> {
        eyre::ensure!(request == self.request, "exact permission changed");
        self.with_valid(|| {
            let controller = self
                .controller
                .upgrade()
                .ok_or_else(|| eyre::eyre!("relationship unavailable"))?;
            let tier = SensitivityTier::from_grant_destination(&request.destination);
            let max_grant_duration_seconds =
                (!self.synthetic_fixture).then(|| controller.max_grant_duration_for_tier(tier));
            let sensitivity_tier = (!self.synthetic_fixture).then_some(tier);
            controller.credential_hub().begin_bound(
                cancel,
                CredentialContext {
                    request,
                    supply: self.supply,
                    synthetic_fixture: self.synthetic_fixture,
                    connected_process_id: pid,
                    provider_state: "idle".into(),
                    max_grant_duration_seconds,
                    sensitivity_tier,
                    display_label,
                    caller_chain,
                },
                Arc::clone(self),
            )
        })
    }
}
