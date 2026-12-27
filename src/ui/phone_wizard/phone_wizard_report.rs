use facet::Facet;
use std::fmt;

/// Guided status summary emitted by `teamy-broker phone wizard` in `--no-ui` / non-TTY mode or
/// when structured stdout output is requested.
#[derive(Facet, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Flat machine-readable wizard status schema for JSON/text CLI output"
)]
pub struct PhoneWizardReport {
    pub step: String,
    pub broker_running: bool,
    pub profile_configured: bool,
    pub java_available: bool,
    pub pairing_runtime_available: bool,
    pub paired: bool,
    pub pairing_window_open: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub pairing_attempt_id: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub connection: Option<String>,
    pub cosigner_registered: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub cosigner_spki_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub connection_string: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub upgrade_command: Option<String>,
    pub next_steps: Vec<String>,
}

impl fmt::Debug for PhoneWizardReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneWizardReport")
            .field("step", &self.step)
            .field("broker_running", &self.broker_running)
            .field("profile_configured", &self.profile_configured)
            .field("java_available", &self.java_available)
            .field("pairing_runtime_available", &self.pairing_runtime_available)
            .field("paired", &self.paired)
            .field("pairing_window_open", &self.pairing_window_open)
            .field("pairing_attempt_id", &self.pairing_attempt_id)
            .field("connection", &self.connection)
            .field("cosigner_registered", &self.cosigner_registered)
            .field("cosigner_spki_sha256", &self.cosigner_spki_sha256)
            .field(
                "connection_string",
                &self.connection_string.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "upgrade_command",
                &self.upgrade_command.as_ref().map(|_| "[present]"),
            )
            .field("next_steps", &self.next_steps)
            .finish()
    }
}
