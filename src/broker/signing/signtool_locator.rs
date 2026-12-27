use super::artifact_integrity::verify_no_reparse_points;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

const SIGNTOOL_EXE: &str = "signtool.exe";

/// Locate `signtool.exe` via explicit override, newest Windows Kits x64 SDK, or absolute `PATH`.
///
/// # Errors
/// Fails if an explicit override is invalid/missing or no `signtool.exe` can be found.
pub fn locate_signtool(explicit_override: Option<&Path>) -> eyre::Result<PathBuf> {
    let kits_bin = env::var_os("ProgramFiles(x86)")
        .map_or_else(|| PathBuf::from(r"C:\Program Files (x86)"), PathBuf::from)
        .join("Windows Kits")
        .join("10")
        .join("bin");
    let path_var = env::var_os("PATH");
    locate_signtool_in(explicit_override, &kits_bin, path_var.as_deref())
}

/// Testable helper resolving `signtool.exe` against explicit SDK and `PATH` roots.
///
/// # Errors
/// Fails if an override is invalid/missing or no absolute `signtool.exe` file is present.
pub fn locate_signtool_in(
    explicit_override: Option<&Path>,
    kits_bin_root: &Path,
    path_var: Option<&OsStr>,
) -> eyre::Result<PathBuf> {
    if let Some(override_path) = explicit_override {
        verify_no_reparse_points(override_path)?;
        eyre::ensure!(
            override_path.is_file(),
            "configured signtool.exe path does not exist"
        );
        return Ok(override_path.to_path_buf());
    }

    if let Some(found) = newest_windows_kits_signtool(kits_bin_root) {
        return Ok(found);
    }

    if let Some(paths) = path_var {
        for dir in env::split_paths(paths) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(SIGNTOOL_EXE);
            if candidate.is_file() && verify_no_reparse_points(&candidate).is_ok() {
                return Ok(candidate);
            }
        }
    }

    Err(eyre::eyre!(
        "signtool.exe not found in Windows Kits or PATH; install Windows 10/11 SDK or configure signtool_path"
    ))
}

fn newest_windows_kits_signtool(kits_bin_root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(kits_bin_root).ok()?;
    let mut candidates: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Some(version) = parse_dotted_version(name_str) else {
            continue;
        };
        let candidate = entry.path().join("x64").join(SIGNTOOL_EXE);
        if candidate.is_file() && verify_no_reparse_points(&candidate).is_ok() {
            candidates.push((version, candidate));
        }
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0));
    candidates.pop().map(|(_, path)| path)
}

fn parse_dotted_version(text: &str) -> Option<Vec<u32>> {
    let mut parts = Vec::new();
    for part in text.split('.') {
        let parsed: u32 = part.parse().ok()?;
        parts.push(parsed);
    }
    (!parts.is_empty()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn prefers_override_then_newest_windows_kits_version_then_absolute_path() {
        let root = env::temp_dir().join(format!("teamy-signtool-loc-{}", Uuid::new_v4()));
        let kits_bin = root.join("kits-bin");
        let old_sdk = kits_bin.join("10.0.19041.0").join("x64");
        let new_sdk = kits_bin.join("10.0.26100.0").join("x64");
        let path_dir = root.join("on-path");
        let override_dir = root.join("override");
        for dir in [&old_sdk, &new_sdk, &path_dir, &override_dir] {
            fs::create_dir_all(dir).unwrap();
        }
        let old_tool = old_sdk.join(SIGNTOOL_EXE);
        let new_tool = new_sdk.join(SIGNTOOL_EXE);
        let path_tool = path_dir.join(SIGNTOOL_EXE);
        let override_tool = override_dir.join(SIGNTOOL_EXE);
        for file in [&old_tool, &new_tool, &path_tool, &override_tool] {
            fs::write(file, b"synthetic").unwrap();
        }

        let joined_path = env::join_paths([Path::new("."), path_dir.as_path()]).unwrap();
        assert_eq!(
            locate_signtool_in(Some(&override_tool), &kits_bin, Some(&joined_path)).unwrap(),
            override_tool
        );
        assert_eq!(
            locate_signtool_in(None, &kits_bin, Some(&joined_path)).unwrap(),
            new_tool
        );

        let empty_kits = root.join("empty-kits");
        fs::create_dir_all(&empty_kits).unwrap();
        assert_eq!(
            locate_signtool_in(None, &empty_kits, Some(&joined_path)).unwrap(),
            path_tool
        );

        let _ = locate_signtool_in(None, &empty_kits, None).unwrap_err();
        fs::remove_dir_all(&root).unwrap();
    }
}
