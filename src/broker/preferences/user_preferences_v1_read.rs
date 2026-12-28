use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::max_app_signing_grant_duration_seconds::MaxAppSigningGrantDurationSeconds;
use super::max_grant_duration_seconds::MaxGrantDurationSeconds;
use super::max_service_update_grant_duration_seconds::MaxServiceUpdateGrantDurationSeconds;
use super::user_preferences::UserPreferences;
use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

const MISSING_OPTIONAL_SENTINEL: &str = "__missing__";

/// Strict read model for schema v1 that captures raw JSON tokens so `null`, strings, or floats cannot coerce to `0`.
///
/// Older v1 files that predate `max_grant_duration_seconds` or per-tier signing duration fields
/// deserialize cleanly using the built-in default caps.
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
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    max_app_signing_grant_duration_seconds: RawJson<'static>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    max_service_update_grant_duration_seconds: RawJson<'static>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    suppress_desktop_dialog_in_fullscreen: RawJson<'static>,
    #[facet(default = RawJson::new(MISSING_OPTIONAL_SENTINEL))]
    auto_route_to_connected_phone: RawJson<'static>,
}

impl UserPreferencesV1Read {
    pub fn into_preferences(self) -> eyre::Result<UserPreferences> {
        let approve =
            parse_cooldown_field(&self.approve_cooldown_seconds, "approve_cooldown_seconds")?;
        let deny = parse_cooldown_field(&self.deny_cooldown_seconds, "deny_cooldown_seconds")?;
        let max_grant_duration = parse_optional_u64(
            &self.max_grant_duration_seconds,
            "max_grant_duration_seconds",
        )?
        .map_or_else(
            || Ok(MaxGrantDurationSeconds::default()),
            MaxGrantDurationSeconds::try_from,
        )?;
        let max_app_signing_grant_duration = parse_optional_u64(
            &self.max_app_signing_grant_duration_seconds,
            "max_app_signing_grant_duration_seconds",
        )?
        .map_or_else(
            || Ok(MaxAppSigningGrantDurationSeconds::default()),
            MaxAppSigningGrantDurationSeconds::try_from,
        )?;
        let max_service_update_grant_duration = parse_optional_u64(
            &self.max_service_update_grant_duration_seconds,
            "max_service_update_grant_duration_seconds",
        )?
        .map_or_else(
            || Ok(MaxServiceUpdateGrantDurationSeconds::default()),
            MaxServiceUpdateGrantDurationSeconds::try_from,
        )?;
        let suppress_desktop_dialog_in_fullscreen = parse_optional_bool(
            &self.suppress_desktop_dialog_in_fullscreen,
            "suppress_desktop_dialog_in_fullscreen",
        )?
        .unwrap_or(UserPreferences::DEFAULT_SUPPRESS_DESKTOP_DIALOG_IN_FULLSCREEN);
        let auto_route_to_connected_phone = parse_optional_bool(
            &self.auto_route_to_connected_phone,
            "auto_route_to_connected_phone",
        )?
        .unwrap_or(UserPreferences::DEFAULT_AUTO_ROUTE_TO_CONNECTED_PHONE);
        Ok(UserPreferences {
            approval_cooldowns: ApprovalCooldowns { approve, deny },
            max_grant_duration,
            max_app_signing_grant_duration,
            max_service_update_grant_duration,
            suppress_desktop_dialog_in_fullscreen,
            auto_route_to_connected_phone,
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

fn parse_optional_u64(
    raw: &RawJson<'static>,
    field_name: &'static str,
) -> eyre::Result<Option<u64>> {
    if raw.as_str() == MISSING_OPTIONAL_SENTINEL {
        return Ok(None);
    }
    let parsed: u64 = raw
        .as_str()
        .trim()
        .parse()
        .wrap_err_with(|| format!("{field_name} must be a nonnegative JSON integer"))?;
    Ok(Some(parsed))
}

fn parse_optional_bool(
    raw: &RawJson<'static>,
    field_name: &'static str,
) -> eyre::Result<Option<bool>> {
    if raw.as_str() == MISSING_OPTIONAL_SENTINEL {
        return Ok(None);
    }
    match raw.as_str().trim() {
        "true" => Ok(Some(true)),
        "false" => Ok(Some(false)),
        _ => Err(eyre::eyre!("{field_name} must be a JSON boolean")),
    }
}
