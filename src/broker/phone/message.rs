use crate::broker::grants::ApprovalDuration;
use crate::protocol::SharedPreviewSnapshot;
use facet::Facet;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
#[derive(Facet)]
pub(super) struct Message {
    pub version: u32,
    pub scope: String,
    pub session_id: String,
    pub sequence: u64,
    pub operation: String,
    pub request_id: Option<String>,
    pub decision: Option<String>,
    #[facet(default)]
    pub duration_seconds: Option<u64>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub cosigner_spki_b64: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub cosignature_b64: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub includes_pfx: Option<bool>,
}
impl Debug for Message {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("PhoneMessage([no-vault])")
    }
}
impl Message {
    pub fn validate(&self, session: &str, sequence: u64) -> eyre::Result<()> {
        eyre::ensure!(
            self.version == 1
                && self.scope == super::SCOPE
                && self.session_id == session
                && self.sequence == sequence,
            "phone protocol rejected"
        );
        match self.operation.as_str() {
            "poll" => eyre::ensure!(
                self.request_id.is_none()
                    && self.decision.is_none()
                    && self.duration_seconds.is_none()
                    && self.cosigner_spki_b64.is_none()
                    && self.cosignature_b64.is_none()
                    && self.includes_pfx.is_none(),
                "phone protocol rejected"
            ),
            "supply" => {
                uuid::Uuid::parse_str(
                    self.request_id
                        .as_deref()
                        .ok_or_else(|| eyre::eyre!("missing request ID"))?,
                )?;
                eyre::ensure!(
                    self.decision.is_none()
                        && self.duration_seconds.is_none()
                        && self.cosigner_spki_b64.is_none()
                        && self.cosignature_b64.is_none()
                        && self.includes_pfx.is_none(),
                    "phone operation rejected"
                );
            }
            "supply-signing" => {
                uuid::Uuid::parse_str(
                    self.request_id
                        .as_deref()
                        .ok_or_else(|| eyre::eyre!("missing signing request ID"))?,
                )?;
                eyre::ensure!(
                    self.decision.is_none()
                        && self.cosigner_spki_b64.is_none()
                        && self.cosignature_b64.is_none(),
                    "phone operation rejected"
                );
                if let Some(secs) = self.duration_seconds {
                    let _ = ApprovalDuration::from_consent_secs(secs)?;
                }
            }
            "decide" => {
                uuid::Uuid::parse_str(
                    self.request_id
                        .as_deref()
                        .ok_or_else(|| eyre::eyre!("missing preview ID"))?,
                )?;
                eyre::ensure!(
                    self.cosigner_spki_b64.is_none()
                        && self.cosignature_b64.is_none()
                        && self.includes_pfx.is_none(),
                    "phone operation rejected"
                );
                match self.decision.as_deref() {
                    Some("approve") => {
                        if let Some(secs) = self.duration_seconds {
                            let _ = ApprovalDuration::from_consent_secs(secs)?;
                        }
                    }
                    Some("deny" | "cancel") => {
                        eyre::ensure!(self.duration_seconds.is_none(), "phone operation rejected");
                    }
                    _ => return Err(eyre::eyre!("phone operation rejected")),
                }
            }
            "register-cosigner" => self.validate_register_cosigner()?,
            "cosign" => self.validate_cosign()?,
            "extend" => {
                uuid::Uuid::parse_str(
                    self.request_id
                        .as_deref()
                        .ok_or_else(|| eyre::eyre!("missing request ID"))?,
                )?;
                eyre::ensure!(
                    self.decision.is_none()
                        && self.duration_seconds.is_none()
                        && self.cosigner_spki_b64.is_none()
                        && self.cosignature_b64.is_none()
                        && self.includes_pfx.is_none(),
                    "phone operation rejected"
                );
            }
            _ => return Err(eyre::eyre!("phone operation rejected")),
        }
        Ok(())
    }

    fn validate_register_cosigner(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.request_id.is_none()
                && self.decision.is_none()
                && self.duration_seconds.is_none()
                && self.cosignature_b64.is_none()
                && self.includes_pfx.is_none(),
            "phone operation rejected"
        );
        let spki = self
            .cosigner_spki_b64
            .as_deref()
            .ok_or_else(|| eyre::eyre!("missing cosigner SPKI"))?;
        eyre::ensure!(
            !spki.is_empty() && spki.len() <= 512,
            "phone operation rejected"
        );
        Ok(())
    }

    fn validate_cosign(&self) -> eyre::Result<()> {
        uuid::Uuid::parse_str(
            self.request_id
                .as_deref()
                .ok_or_else(|| eyre::eyre!("missing cosign ID"))?,
        )?;
        eyre::ensure!(
            self.duration_seconds.is_none()
                && self.cosigner_spki_b64.is_none()
                && self.includes_pfx.is_none(),
            "phone operation rejected"
        );
        match self.decision.as_deref() {
            Some("approve") => {
                let sig = self
                    .cosignature_b64
                    .as_deref()
                    .ok_or_else(|| eyre::eyre!("missing cosignature"))?;
                eyre::ensure!(
                    !sig.is_empty() && sig.len() <= 512,
                    "phone operation rejected"
                );
            }
            Some("deny" | "cancel") => {
                eyre::ensure!(self.cosignature_b64.is_none(), "phone operation rejected");
            }
            _ => return Err(eyre::eyre!("phone operation rejected")),
        }
        Ok(())
    }

    /// Return the explicitly requested duration preset, or `None` when omitted (defaulting to `Once15m`).
    pub fn explicit_approval_duration(&self) -> eyre::Result<Option<ApprovalDuration>> {
        self.duration_seconds
            .map(ApprovalDuration::from_consent_secs)
            .transpose()
    }

    /// Decode an incoming JSON message strictly so `duration_seconds` cannot coerce from strings,
    /// negatives, or floats.
    pub fn from_json(value: &str) -> eyre::Result<Self> {
        let decoded: super::message_read_model::MessageReadModel =
            facet_json::from_str(value).map_err(|_redacted| eyre::eyre!("invalid metadata"))?;
        decoded.into_message()
    }
}
#[derive(Facet, Debug)]
pub(super) struct Reply {
    pub version: u32,
    pub scope: String,
    pub session_id: String,
    pub sequence: u64,
    pub pending: Option<SharedPreviewSnapshot>,
    pub accepted: Option<bool>,
}
