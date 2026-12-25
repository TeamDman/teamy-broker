use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::max_grant_duration_seconds::MaxGrantDurationSeconds;
use super::user_preferences::UserPreferences;
use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

const MISSING_OPTIONAL_SENTINEL: &str = "__missing__";

/// Strict read model for schema v1 that captures raw JSON tokens so `null`, strings, or floats cannot coerce to `0`.
///
/// Older v1 files that predate `max_grant_duration_seconds` deserialize cleanly using the built-in default cap.
#[derive(Debug, Facet)]
#[facet(deny_unknown_fields)]
pub(super) struct UserPreferencesV1Read {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
    #[facet(default = RawJson::new("null"))]
    approve_cooldown_seconds: RawJson<'static>,
    #[facet(default = RawJson::new("null"))]
    deny_cooldown_seconds: RawJson<'static>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    max_grant_duration_seconds: RawJson<'static>,
}

impl UserPreferencesV1Read {
    pub fn into_preferences(self) -> eyre::Result<UserPreferences> {
        let approve =
            parse_cooldown_field(&self.approve_cooldown_seconds, "approve_cooldown_seconds")?;
        let deny = parse_cooldown_field(&self.deny_cooldown_seconds, "deny_cooldown_seconds")?;
        let max_grant_duration =
            parse_optional_max_grant_duration(&self.max_grant_duration_seconds)?;
        Ok(UserPreferences {
            approval_cooldowns: ApprovalCooldowns { approve, deny },
            max_grant_duration,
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

fn parse_optional_max_grant_duration(
    raw: &RawJson<'static>,
) -> eyre::Result<MaxGrantDurationSeconds> {
    if raw.as_str() == MISSING_OPTIONAL_SENTINEL {
        return Ok(MaxGrantDurationSeconds::default());
    }
    let parsed: u64 = raw
        .as_str()
        .trim()
        .parse()
        .wrap_err("max_grant_duration_seconds must be a nonnegative JSON integer")?;
    Ok(MaxGrantDurationSeconds::try_from(parsed)?)
}
