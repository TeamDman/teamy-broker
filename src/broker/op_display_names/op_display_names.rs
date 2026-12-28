use super::op_display_names_preflight::OpDisplayNamesPreflight;
use super::op_display_names_v1::OpDisplayNamesV1;
use crate::paths::AppHome;
use crate::platform::atomic_file::replace_file;
use std::collections::BTreeMap;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::str;
use uuid::Uuid;

pub const OP_DISPLAY_NAMES_FILE_NAME: &str = "op-display-names.json";
pub const OP_DISPLAY_NAMES_SCHEMA_VERSION: u32 = OpDisplayNamesV1::SCHEMA_VERSION;
const MAX_OP_DISPLAY_NAMES_BYTES: usize = 65_536;
const MAX_DISPLAY_NAME_LEN: usize = 256;

/// Non-secret local mapping from opaque 1Password vault/item IDs to human-readable display labels.
///
/// Stored at `%LOCALAPPDATA%\teamy-broker\op-display-names.json` and read non-destructively when
/// rendering desktop approval dialogs without ever invoking `op` or triggering Windows Hello.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OpDisplayNames {
    /// Maps `<vault_id>` -> human-readable vault name (e.g. `"teamy-software"`).
    pub vaults: BTreeMap<String, String>,
    /// Maps `<vault_id>/<item_id>` -> human-readable item title (e.g. `"Teamy Service Update Signing"`).
    pub items: BTreeMap<String, String>,
}

impl OpDisplayNames {
    /// Validate every vault and item display-name mapping.
    ///
    /// # Errors
    /// Rejects empty keys/labels, control characters, malformed item keys, or overlong values.
    pub fn validate(&self) -> eyre::Result<()> {
        for (vault_id, vault_name) in &self.vaults {
            validate_segment_key(vault_id, "vault key")?;
            validate_display_label(vault_name, "vault display name")?;
        }
        for (item_key, item_title) in &self.items {
            let mut parts = item_key.split('/');
            let vault_part = parts.next().unwrap_or("");
            let item_part = parts.next().unwrap_or("");
            eyre::ensure!(
                parts.next().is_none(),
                "item display name key must have <vault_id>/<item_id> format"
            );
            validate_segment_key(vault_part, "item vault key")?;
            validate_segment_key(item_part, "item id key")?;
            validate_display_label(item_title, "item display name")?;
        }
        Ok(())
    }

    /// Load `op-display-names.json` from `home`, returning `Ok(None)` when absent.
    ///
    /// # Errors
    /// Returns I/O, size-limit, UTF-8, unsupported-schema, or validation errors.
    pub fn load_optional(home: &AppHome) -> eyre::Result<Option<Self>> {
        let path = home.file_path(OP_DISPLAY_NAMES_FILE_NAME);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(u64::try_from(MAX_OP_DISPLAY_NAMES_BYTES + 1)?)
            .read_to_end(&mut bytes)?;
        eyre::ensure!(
            bytes.len() <= MAX_OP_DISPLAY_NAMES_BYTES,
            "op display names file exceeds the {MAX_OP_DISPLAY_NAMES_BYTES}-byte size limit"
        );
        let text = str::from_utf8(&bytes)?;
        Self::parse_json(text).map(Some)
    }

    /// Non-destructively load display names for an approval dialog from the default `AppHome`.
    #[must_use]
    pub fn load_for_dialog() -> Self {
        match AppHome::resolve() {
            Ok(home) => Self::load_for_dialog_in(&home),
            Err(_) => Self::default(),
        }
    }

    /// Non-destructively load display names for an approval dialog from an explicit `AppHome`.
    #[must_use]
    pub fn load_for_dialog_in(home: &AppHome) -> Self {
        match Self::load_optional(home) {
            Ok(Some(names)) => names,
            Ok(None) => Self::default(),
            Err(error) => {
                tracing::warn!(
                    %error,
                    kind = ?error.downcast_ref::<io::Error>().map(io::Error::kind),
                    "Could not load op-display-names.json; falling back to raw op:// references"
                );
                Self::default()
            }
        }
    }

    /// Parse and validate a schema v1 display-name map JSON document.
    ///
    /// # Errors
    /// Rejects unsupported schema versions, unknown fields, or invalid labels.
    pub fn parse_json(input: &str) -> eyre::Result<Self> {
        let preflight: OpDisplayNamesPreflight = facet_json::from_str(input)?;
        let version = preflight.schema_version()?;
        eyre::ensure!(
            version == OpDisplayNamesV1::SCHEMA_VERSION,
            "unsupported op display names schema_version {version}; supported version is {}",
            OpDisplayNamesV1::SCHEMA_VERSION
        );
        let document: OpDisplayNamesV1 = facet_json::from_str(input)?;
        document.into_display_names()
    }

    /// Serialize this map as schema v1 JSON.
    ///
    /// # Errors
    /// Rejects invalid entries or documents exceeding the size limit.
    pub fn to_json(&self) -> eyre::Result<String> {
        self.validate()?;
        let encoded = facet_json::to_string_pretty(&OpDisplayNamesV1::from(self))?;
        eyre::ensure!(
            encoded.len() <= MAX_OP_DISPLAY_NAMES_BYTES,
            "op display names file exceeds the {MAX_OP_DISPLAY_NAMES_BYTES}-byte size limit"
        );
        Ok(encoded)
    }

    /// Atomically publish `op-display-names.json` into `home`, returning whether bytes changed.
    ///
    /// # Errors
    /// Returns validation, directory creation, I/O, or atomic replacement errors.
    pub fn save(&self, home: &AppHome) -> eyre::Result<bool> {
        let encoded = self.to_json()?;
        let destination = home.file_path(OP_DISPLAY_NAMES_FILE_NAME);
        match fs::read(&destination) {
            Ok(bytes) if bytes == encoded.as_bytes() => return Ok(false),
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            Ok(_) | Err(_) => {}
        }
        home.ensure_dir()?;
        let temporary = home.file_path(&format!("op-display-names-{}.tmp", Uuid::new_v4()));
        let result = (|| -> eyre::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(encoded.as_bytes())?;
            file.sync_all()?;
            drop(file);
            replace_file(&temporary, &destination).map_err(Into::into)
        })();
        let _ = fs::remove_file(&temporary);
        result?;
        Ok(true)
    }

    /// Resolves a human-readable display string for `op://<vault>/<item>/<field>` when either
    /// the vault or `<vault>/<item>` is mapped.
    #[must_use]
    pub fn resolve_reference(&self, reference: &str) -> Option<String> {
        let (vault, item, field) = parse_op_reference(reference)?;
        let item_key = format!("{vault}/{item}");
        let vault_label = self.vaults.get(vault).map(String::as_str);
        let item_label = self.items.get(&item_key).map(String::as_str);
        if vault_label.is_none() && item_label.is_none() {
            return None;
        }
        let displayed_vault = vault_label.unwrap_or(vault);
        let displayed_item = item_label.unwrap_or(item);
        Some(format!("{displayed_vault} / {displayed_item} ({field})"))
    }

    /// Formats a configured label (e.g. from [`crate::broker::signing_profile::SigningProfile`])
    /// alongside the field segment of an `op://<vault>/<item>/<field>` reference.
    #[must_use]
    pub fn format_labeled_reference(label: &str, reference: &str) -> String {
        match parse_op_reference(reference) {
            Some((_, _, field)) => format!("{label} ({field})"),
            None => label.to_owned(),
        }
    }
}

pub(crate) fn parse_op_reference(reference: &str) -> Option<(&str, &str, &str)> {
    let rest = reference.strip_prefix("op://")?;
    let mut parts = rest.splitn(3, '/');
    let vault = parts.next()?;
    let item = parts.next()?;
    let field = parts.next()?;
    if vault.is_empty() || item.is_empty() || field.is_empty() {
        return None;
    }
    Some((vault, item, field))
}

fn validate_segment_key(key: &str, label: &str) -> eyre::Result<()> {
    eyre::ensure!(
        !key.is_empty()
            && key.len() <= MAX_DISPLAY_NAME_LEN
            && !key.contains('/')
            && !key.chars().any(char::is_control),
        "{label} is invalid"
    );
    Ok(())
}

fn validate_display_label(value: &str, label: &str) -> eyre::Result<()> {
    eyre::ensure!(
        !value.trim().is_empty()
            && value.len() <= MAX_DISPLAY_NAME_LEN
            && !value.chars().any(char::is_control),
        "{label} is invalid"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn roundtrips_and_resolves_friendly_names_without_invoking_op() {
        let home = AppHome(env::temp_dir().join(format!("teamy-op-names-{}", Uuid::new_v4())));
        assert_eq!(OpDisplayNames::load_optional(&home).unwrap(), None);
        assert_eq!(
            OpDisplayNames::load_for_dialog_in(&home),
            OpDisplayNames::default()
        );

        let mut names = OpDisplayNames::default();
        names
            .vaults
            .insert("Synthetic".into(), "teamy-software".into());
        names.items.insert(
            "Synthetic/ItemOne".into(),
            "Teamy Service Update Signing".into(),
        );

        assert!(names.save(&home).unwrap());
        assert!(!names.save(&home).unwrap());
        let loaded = OpDisplayNames::load_for_dialog_in(&home);
        assert_eq!(loaded, names);

        assert_eq!(
            loaded
                .resolve_reference("op://Synthetic/ItemOne/pfx_base64")
                .as_deref(),
            Some("teamy-software / Teamy Service Update Signing (pfx_base64)")
        );
        assert_eq!(
            loaded
                .resolve_reference("op://Synthetic/UnmappedItem/token")
                .as_deref(),
            Some("teamy-software / UnmappedItem (token)")
        );
        assert_eq!(
            loaded.resolve_reference("op://YourVault/UnmappedItem/token"),
            None
        );
        assert_eq!(
            OpDisplayNames::format_labeled_reference(
                "teamy-software / Teamy App & Script Signing",
                "op://Synthetic/ItemTwo/pfx_base64"
            ),
            "teamy-software / Teamy App & Script Signing (pfx_base64)"
        );

        for invalid in [
            "{}",
            r#"{"schema_version":2}"#,
            r#"{"schema_version":1,"unknown":{}}"#,
            r#"{"schema_version":1,"vaults":{"":"bad"}}"#,
            r#"{"schema_version":1,"vaults":{"v1":"   "}}"#,
            r#"{"schema_version":1,"items":{"no-slash":"bad"}}"#,
            r#"{"schema_version":1,"items":{"a/b/c":"bad"}}"#,
        ] {
            let _ = OpDisplayNames::parse_json(invalid).unwrap_err();
        }

        fs::write(home.file_path(OP_DISPLAY_NAMES_FILE_NAME), b"{broken").unwrap();
        assert_eq!(
            OpDisplayNames::load_for_dialog_in(&home),
            OpDisplayNames::default()
        );

        fs::remove_file(home.file_path(OP_DISPLAY_NAMES_FILE_NAME)).unwrap();
        fs::remove_dir(&home.0).unwrap();
    }
}
