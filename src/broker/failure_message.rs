use super::phone::config::phone_config_error::PhoneConfigError;
use super::preferences::PreferencesError;
use crate::platform::user_setup::SetupError;
/// Classify into reviewed static messages. Error payloads are never diagnostic output.
use crate::protocol::FailureKind;
#[must_use]
pub fn classify(error: &eyre::Report) -> &'static str {
    if let Some(error) = error.downcast_ref::<SetupError>() {
        return error.message();
    }
    if let Some(error) = error.downcast_ref::<PhoneConfigError>() {
        return error.message();
    }
    if let Some(error) = error.downcast_ref::<PreferencesError>() {
        return error.message();
    }
    if error.downcast_ref::<FailureKind>() == Some(&FailureKind::ShutdownBlocked) {
        return FailureKind::ShutdownBlocked.message();
    }
    match error.to_string().as_str() {
        "invalid command line" => "Invalid command line; use --help",
        "application home must be an absolute path" => "Application home must be an absolute path",
        "select exactly one of --all or --lease-id" => "Select exactly one of --all or --lease-id",
        "select at most one of --enable or --disable" => {
            "Select at most one of --enable or --disable"
        }
        "broker readiness deadline exceeded" => {
            "Broker did not become ready before the startup deadline"
        }
        "broker shutdown status unsupported; update broker explicitly" => {
            "Broker lacks guarded shutdown status; update it explicitly before stopping"
        }
        "broker unavailable" => "Broker is not running; start serve explicitly",
        "broker access denied" => {
            "Access to the broker endpoint was denied; use an authorized execution context without weakening its ACL"
        }
        "broker control failed" => {
            "Broker refused the operation or cache cleanup failed; inspect redacted status"
        }
        "broker shutdown deadline exceeded" => "Broker did not finish shutdown before the deadline",
        "cache cleanup incomplete" => {
            "Lease access was removed, but persistent cleanup is incomplete"
        }
        "incompatible broker; refusing autostart" => {
            "Existing broker is incompatible; update it explicitly"
        }
        "phone pairing runtime missing" => PhoneConfigError::PairingRuntimeUnavailable.message(),
        "configured java executable unavailable" => PhoneConfigError::JavaUnavailable.message(),
        _ => "Command failed; check configuration and diagnostic events",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_errors_classify_to_actionable_static_messages() {
        for variant in [
            SetupError::NotCompleted,
            SetupError::UserMismatch,
            SetupError::InvalidSetupRecord,
            SetupError::NonInteractiveDesktop,
            SetupError::OpExecutableMissing,
            SetupError::OpUnavailable,
            SetupError::OpAccountsUnavailable,
            SetupError::SaveFailed,
        ] {
            let report = eyre::Report::new(variant);
            assert_eq!(classify(&report), variant.message());
            assert_ne!(
                classify(&report),
                "Command failed; check configuration and diagnostic events"
            );
        }
    }

    #[test]
    fn preferences_errors_classify_to_actionable_static_messages() {
        for variant in [
            PreferencesError::RelativeHome,
            PreferencesError::CooldownOutOfRange,
            PreferencesError::NoSettingsSpecified,
            PreferencesError::AccessDenied,
            PreferencesError::ReadFailed,
            PreferencesError::NoResetTargetSpecified,
            PreferencesError::ConflictingResetTargets,
            PreferencesError::InvalidPreferences,
            PreferencesError::PublicationFailed,
        ] {
            let report = eyre::Report::new(variant);
            assert_eq!(classify(&report), variant.message());
            assert_ne!(
                classify(&report),
                "Command failed; check configuration and diagnostic events"
            );
        }
    }

    #[test]
    fn phone_config_errors_classify_to_actionable_static_messages() {
        for variant in [
            PhoneConfigError::RelativeHome,
            PhoneConfigError::MissingOrInvalidProfile,
            PhoneConfigError::JavaUnavailable,
            PhoneConfigError::PairingRuntimeUnavailable,
            PhoneConfigError::BrokerActive,
            PhoneConfigError::ProtectedIdentityUnavailable,
            PhoneConfigError::PairedProfileChange,
            PhoneConfigError::PublicationFailed,
        ] {
            let report = eyre::Report::new(variant);
            assert_eq!(classify(&report), variant.message());
            assert_ne!(
                classify(&report),
                "Command failed; check configuration and diagnostic events"
            );
        }
        let runtime_msg = classify(&eyre::Report::new(
            PhoneConfigError::PairingRuntimeUnavailable,
        ));
        assert!(runtime_msg.contains("install.ps1"), "{runtime_msg}");
        assert!(runtime_msg.contains("package-broker.ps1"), "{runtime_msg}");
    }
}
