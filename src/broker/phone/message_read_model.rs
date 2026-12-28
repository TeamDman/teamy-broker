use super::message::Message;
use facet::Facet;
use facet_json::RawJson;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

const MISSING_OPTIONAL_SENTINEL: &str = "__missing__";

/// Strict read model for incoming phone messages so quoted strings, negative values, or floats
/// cannot coerce into `duration_seconds`.
#[derive(Facet)]
#[facet(deny_unknown_fields)]
pub(super) struct MessageReadModel {
    pub version: u32,
    pub scope: String,
    pub session_id: String,
    pub sequence: u64,
    pub operation: String,
    pub request_id: Option<String>,
    pub decision: Option<String>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    pub duration_seconds: RawJson<'static>,
    #[facet(default)]
    pub cosigner_spki_b64: Option<String>,
    #[facet(default)]
    pub cosignature_b64: Option<String>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    pub includes_pfx: RawJson<'static>,
}

impl Debug for MessageReadModel {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("PhoneMessageReadModel([no-vault])")
    }
}

impl MessageReadModel {
    pub fn into_message(self) -> eyre::Result<Message> {
        let raw = self.duration_seconds.as_str().trim();
        let duration_seconds = if raw == MISSING_OPTIONAL_SENTINEL || raw == "null" {
            None
        } else {
            let parsed: u64 = raw
                .parse()
                .map_err(|_redacted| eyre::eyre!("invalid metadata"))?;
            Some(parsed)
        };
        let raw_pfx = self.includes_pfx.as_str().trim();
        let includes_pfx = match raw_pfx {
            MISSING_OPTIONAL_SENTINEL | "null" => None,
            "true" => Some(true),
            "false" => Some(false),
            _ => return Err(eyre::eyre!("invalid metadata")),
        };
        Ok(Message {
            version: self.version,
            scope: self.scope,
            session_id: self.session_id,
            sequence: self.sequence,
            operation: self.operation,
            request_id: self.request_id,
            decision: self.decision,
            duration_seconds,
            cosigner_spki_b64: self.cosigner_spki_b64,
            cosignature_b64: self.cosignature_b64,
            includes_pfx,
        })
    }
}
