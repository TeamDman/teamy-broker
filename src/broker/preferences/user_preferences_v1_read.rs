use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::user_preferences::UserPreferences;
use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

/// Strict read model for schema v1 that captures raw JSON tokens so `null`, strings, or floats cannot coerce to `0`.
#[derive(Debug, Facet)]
#[facet(deny_unknown_fields)]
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
