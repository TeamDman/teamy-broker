use super::artifact_integrity::verify_no_reparse_points;
use crate::broker::phone::config::PhoneProfile;
use crate::paths::AppHome;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

const JAVA_EXE: &str = "java.exe";

/// Resolved absolute paths to `java.exe` and Android SDK `build-tools/*/lib/apksigner.jar`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkSignerTools {
    pub java_exe: PathBuf,
    pub apksigner_jar: PathBuf,
}

/// Locate `java.exe` and Android SDK `apksigner.jar` using explicit profile overrides,
/// environment SDK paths, `%LOCALAPPDATA%\Android\Sdk`, configured `phone-profile.json` JDK,
/// or absolute `PATH` entries.
///
/// # Errors
/// Fails if overrides are invalid/missing or either tool cannot be verified without reparse points.
pub fn locate_apksigner(
    android_sdk_override: Option<&Path>,
    java_bin_override: Option<&Path>,
) -> eyre::Result<ApkSignerTools> {
    let default_sdk = directories_next::BaseDirs::new()
        .map(|dirs| dirs.data_local_dir().join("Android").join("Sdk"));
    let sdk_env = env::var_os("ANDROID_SDK_ROOT")
        .or_else(|| env::var_os("ANDROID_HOME"))
        .map(PathBuf::from);
    let java_home = env::var_os("JAVA_HOME").map(PathBuf::from);
    let phone_profile_java = AppHome::resolve()
        .ok()
        .and_then(|home| PhoneProfile::load(&home).ok())
        .map(|profile| profile.java.into_path_buf());
    let path_var = env::var_os("PATH");

    locate_apksigner_in(
        android_sdk_override,
        sdk_env.as_deref(),
        default_sdk.as_deref(),
        java_bin_override,
        java_home.as_deref(),
        phone_profile_java.as_deref(),
        path_var.as_deref(),
    )
}

/// Testable helper resolving `java.exe` and `apksigner.jar` against explicit candidate roots.
///
/// # Errors
/// Fails if any explicit override is missing/invalid or no valid `java.exe` + `apksigner.jar` pair exists.
pub fn locate_apksigner_in(
    android_sdk_override: Option<&Path>,
    sdk_env: Option<&Path>,
    default_sdk: Option<&Path>,
    java_bin_override: Option<&Path>,
    java_home: Option<&Path>,
    phone_profile_java: Option<&Path>,
    path_var: Option<&OsStr>,
) -> eyre::Result<ApkSignerTools> {
    let apksigner_jar = resolve_apksigner_jar(android_sdk_override, sdk_env, default_sdk)?;
    let java_exe = resolve_java_exe(java_bin_override, java_home, phone_profile_java, path_var)?;
    Ok(ApkSignerTools {
        java_exe,
        apksigner_jar,
    })
}

fn resolve_apksigner_jar(
    override_root: Option<&Path>,
    sdk_env: Option<&Path>,
    default_sdk: Option<&Path>,
) -> eyre::Result<PathBuf> {
    if let Some(root) = override_root {
        verify_no_reparse_points(root)?;
        return newest_apksigner_jar(root).ok_or_else(|| {
            eyre::eyre!("configured android_sdk_root has no build-tools/*/lib/apksigner.jar")
        });
    }
    for candidate in [sdk_env, default_sdk].into_iter().flatten() {
        if candidate.is_absolute()
            && verify_no_reparse_points(candidate).is_ok()
            && let Some(found) = newest_apksigner_jar(candidate)
        {
            return Ok(found);
        }
    }
    Err(eyre::eyre!(
        "Android SDK build-tools apksigner.jar not found; install Android build-tools or configure android_sdk_root in signing-profile"
    ))
}

fn resolve_java_exe(
    override_path: Option<&Path>,
    java_home: Option<&Path>,
    phone_profile_java: Option<&Path>,
    path_var: Option<&OsStr>,
) -> eyre::Result<PathBuf> {
    if let Some(configured) = override_path {
        let candidate = if configured.is_dir() {
            configured.join(JAVA_EXE)
        } else {
            configured.to_path_buf()
        };
        verify_no_reparse_points(&candidate)?;
        eyre::ensure!(
            candidate.is_file(),
            "configured java_bin does not point to an existing java.exe"
        );
        return Ok(candidate);
    }

    if let Some(home) = java_home
        && home.is_absolute()
    {
        let candidate = home.join("bin").join(JAVA_EXE);
        if candidate.is_file() && verify_no_reparse_points(&candidate).is_ok() {
            return Ok(candidate);
        }
    }

    if let Some(profile_java) = phone_profile_java
        && profile_java.is_absolute()
        && profile_java.is_file()
        && verify_no_reparse_points(profile_java).is_ok()
    {
        return Ok(profile_java.to_path_buf());
    }

    if let Some(paths) = path_var {
        for dir in env::split_paths(paths) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(JAVA_EXE);
            if candidate.is_file() && verify_no_reparse_points(&candidate).is_ok() {
                return Ok(candidate);
            }
        }
    }

    Err(eyre::eyre!(
        "java.exe not found; configure java_bin in signing-profile or install a JDK"
    ))
}

fn newest_apksigner_jar(sdk_root: &Path) -> Option<PathBuf> {
    let build_tools = sdk_root.join("build-tools");
    let entries = fs::read_dir(&build_tools).ok()?;
    let mut candidates: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let version_part = name_str.split('-').next().unwrap_or(name_str);
        let Some(version) = parse_dotted_version(version_part) else {
            continue;
        };
        let jar = entry.path().join("lib").join("apksigner.jar");
        if jar.is_file() && verify_no_reparse_points(&jar).is_ok() {
            candidates.push((version, jar));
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
    fn locates_newest_build_tools_apksigner_and_supports_java_bin_dir_or_exe_override() {
        let root = env::temp_dir().join(format!("teamy-apksigner-loc-{}", Uuid::new_v4()));
        let sdk = root.join("sdk");
        let old_bt = sdk.join("build-tools").join("34.0.0").join("lib");
        let new_bt = sdk.join("build-tools").join("35.0.1").join("lib");
        let jdk_bin = root.join("jdk").join("bin");
        for dir in [&old_bt, &new_bt, &jdk_bin] {
            fs::create_dir_all(dir).unwrap();
        }
        let old_jar = old_bt.join("apksigner.jar");
        let new_jar = new_bt.join("apksigner.jar");
        let java_exe = jdk_bin.join("java.exe");
        for file in [&old_jar, &new_jar, &java_exe] {
            fs::write(file, b"synthetic").unwrap();
        }

        // Override accepts jdk/bin directory OR direct java.exe path.
        let by_dir =
            locate_apksigner_in(Some(&sdk), None, None, Some(&jdk_bin), None, None, None).unwrap();
        assert_eq!(by_dir.apksigner_jar, new_jar);
        assert_eq!(by_dir.java_exe, java_exe);

        let by_exe =
            locate_apksigner_in(None, Some(&sdk), None, Some(&java_exe), None, None, None).unwrap();
        assert_eq!(by_exe.apksigner_jar, new_jar);
        assert_eq!(by_exe.java_exe, java_exe);

        // Falls back to phone_profile_java when java_bin and JAVA_HOME are absent.
        let by_profile =
            locate_apksigner_in(None, None, Some(&sdk), None, None, Some(&java_exe), None).unwrap();
        assert_eq!(by_profile.java_exe, java_exe);

        // Missing SDK or missing Java fails cleanly.
        let empty = root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        drop(
            locate_apksigner_in(Some(&empty), None, None, Some(&java_exe), None, None, None)
                .unwrap_err(),
        );
        drop(locate_apksigner_in(Some(&sdk), None, None, None, None, None, None).unwrap_err());

        fs::remove_dir_all(&root).unwrap();
    }
}
