use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::user_preferences::UserPreferences;
use super::user_preferences_v1::UserPreferencesV1;
use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

/// Strict read model for schema v1 that captures raw JSON tokens so `null`, strings, or floats cannot coerce to `0`.
#[derive(Debug, Facet)]
pub(super) struct UserPreferencesV1Read {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
    #[facet(default = RawJson::new("null"))]
    approve_cooldown_seconds: RawJson<'static>,
    #[facet(default = RawJson::new("null"))]
    deny_cooldown_seconds: RawJson<'static>,
}

impl UserPreferencesV1Read {
    pub fn into_preferences(self) -> eyre::Result<UserPreferences> {
        let version: u32 = self
            .schema_version
            .as_str()
            .trim()
            .parse()
            .wrap_err("preferences schema_version must be an unsigned integer")?;
        eyre::ensure!(
            version == UserPreferencesV1::SCHEMA_VERSION,
            "expected preferences schema_version {}, got {version}",
            UserPreferencesV1::SCHEMA_VERSION
        );
        let approve =
            parse_cooldown_field(&self.approve_cooldown_seconds, "approve_cooldown_seconds")?;
        let deny = parse_cooldown_field(&self.deny_cooldown_seconds, "deny_cooldown_seconds")?;
        Ok(UserPreferences {
            approval_cooldowns: ApprovalCooldowns { approve, deny },
        })
    }
}

fn parse_cooldown_field(
    raw: &RawJson<'static>,
    field_name: &'static str,
) -> eyre::Result<ApprovalCooldownSeconds> {
    let parsed: u64 = raw
        .as_str()
        .trim()
        .parse()
        .wrap_err_with(|| format!("{field_name} must be a nonnegative JSON integer"))?;
    ApprovalCooldownSeconds::try_from(parsed)
}
