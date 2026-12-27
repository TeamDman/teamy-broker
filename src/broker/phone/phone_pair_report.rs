use crate::protocol::PhoneStatus;
use crate::protocol::phone_status::PhoneConnectionState;
use crate::protocol::phone_status::PhoneDiagnostic;
use crate::protocol::phone_status::PhoneRuntimeState;
use facet::Facet;
use std::fmt;

/// Output report returned by `teamy-broker phone pair`.
///
/// Preserves every field of [`PhoneStatus`] while optionally attaching the non-secret copyable
/// `teamy-broker-connect://v1?...` URI when `phone-profile.json` is configured locally.
#[derive(Facet)]
pub struct PhonePairReport {
    pub paired: bool,
    pub pairing_window_open: bool,
    #[facet(default)]
    pub pairing_attempt_id: Option<String>,
    pub listener: bool,
    pub connection: PhoneConnectionState,
    pub runtime: PhoneRuntimeState,
    pub diagnostic: PhoneDiagnostic,
    pub scope: String,
    pub peer: String,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub pairing_runtime_available: Option<bool>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub connection_string: Option<String>,
}

impl PhonePairReport {
    #[must_use]
    pub fn from_status(status: PhoneStatus, connection_string: Option<String>) -> Self {
        Self {
            paired: status.paired,
            pairing_window_open: status.pairing_window_open,
            pairing_attempt_id: status.pairing_attempt_id,
            listener: status.listener,
            connection: status.connection,
            runtime: status.runtime,
            diagnostic: status.diagnostic,
            scope: status.scope,
            peer: status.peer,
            pairing_runtime_available: status.pairing_runtime_available,
            connection_string,
        }
    }
}

impl fmt::Debug for PhonePairReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhonePairReport")
            .field("paired", &self.paired)
            .field("pairing_window_open", &self.pairing_window_open)
            .field("pairing_attempt_id", &self.pairing_attempt_id)
            .field("listener", &self.listener)
            .field("connection", &self.connection)
            .field("runtime", &self.runtime)
            .field("diagnostic", &self.diagnostic)
            .field("scope", &self.scope)
            .field("peer", &self.peer)
            .field("pairing_runtime_available", &self.pairing_runtime_available)
            .field(
                "connection_string",
                &self.connection_string.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_connection_string_while_json_preserves_it() {
        let status = PhoneStatus {
            paired: false,
            pairing_window_open: true,
            pairing_attempt_id: Some("00000000-0000-4000-8000-000000000001".into()),
            listener: true,
            connection: PhoneConnectionState::Disconnected,
            runtime: PhoneRuntimeState::Running,
            diagnostic: PhoneDiagnostic::default(),
            scope: "persistent-no-vault-preview-v1".into(),
            peer: "redacted".into(),
            pairing_runtime_available: Some(true),
        };
        let uri = "teamy-broker-connect://v1?desktop=SYNTHETIC_DESKTOP&phone=SYNTHETIC_PHONE&desktop_node=n1&phone_node=n2";
        let report = PhonePairReport::from_status(status, Some(uri.to_owned()));
        let debug = format!("{report:?}");
        assert!(!debug.contains("SYNTHETIC_DESKTOP"));
        assert!(debug.contains("[redacted]"));
        let json = facet_json::to_string(&report).unwrap();
        assert!(json.contains("SYNTHETIC_DESKTOP"));
        assert!(json.contains("00000000-0000-4000-8000-000000000001"));
    }
}
