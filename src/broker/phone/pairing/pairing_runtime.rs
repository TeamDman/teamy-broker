use std::env;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;

const REQUIRED_RUNTIME_FILES: &[(&str, &str)] = &[
    ("build/ukey2-worker.jar", "pairing/build/ukey2-worker.jar"),
    (
        "deps/protobuf-java-3.25.9.jar",
        "pairing/deps/protobuf-java-3.25.9.jar",
    ),
    (
        "deps/guava-33.7.2-android.jar",
        "pairing/deps/guava-33.7.2-android.jar",
    ),
    ("deps/jsr305-3.0.2.jar", "pairing/deps/jsr305-3.0.2.jar"),
    (
        "deps/failureaccess-1.0.3.jar",
        "pairing/deps/failureaccess-1.0.3.jar",
    ),
];

/// Runtime artifacts distributed beside the broker, independent of its build checkout.
pub(crate) struct PairingRuntime(PathBuf);

impl PairingRuntime {
    pub(crate) fn installed() -> eyre::Result<Self> {
        let executable =
            env::current_exe().map_err(|_redacted| eyre::eyre!("pairing runtime unavailable"))?;
        Self::beside(&executable)
    }

    pub(crate) fn beside(executable: &Path) -> eyre::Result<Self> {
        eyre::ensure!(executable.is_absolute(), "pairing runtime unavailable");
        let directory = executable
            .parent()
            .ok_or_else(|| eyre::eyre!("pairing runtime unavailable"))?;
        Ok(Self(directory.join("pairing")))
    }

    /// Return safe, relative names of required pairing runtime files missing under `root`.
    /// Never includes absolute filesystem paths or user directory names.
    #[must_use]
    pub(crate) fn missing_files_in(root: &Path) -> Vec<&'static str> {
        REQUIRED_RUNTIME_FILES
            .iter()
            .filter_map(|(subpath, label)| (!root.join(subpath).is_file()).then_some(*label))
            .collect()
    }

    /// Return safe, relative names of required pairing runtime files missing beside the broker.
    #[must_use]
    pub(crate) fn missing_files(&self) -> Vec<&'static str> {
        Self::missing_files_in(&self.0)
    }

    /// Non-destructive check verifying every required pairing runtime jar is present.
    #[must_use]
    pub(crate) fn is_available(&self) -> bool {
        self.missing_files().is_empty()
    }

    /// Check whether the installed broker executable has its adjacent `pairing/` runtime available.
    #[must_use]
    pub(crate) fn installed_available() -> bool {
        Self::installed().is_ok_and(|runtime| runtime.is_available())
    }

    /// Return safe relative names of missing pairing runtime files beside the current executable.
    #[must_use]
    pub(crate) fn installed_missing_files() -> Vec<&'static str> {
        match Self::installed() {
            Ok(runtime) => runtime.missing_files(),
            Err(_) => REQUIRED_RUNTIME_FILES
                .iter()
                .map(|(_, label)| *label)
                .collect(),
        }
    }

    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }

    #[cfg(test)]
    pub(crate) fn development_fixture() -> Self {
        Self(Path::new(env!("CARGO_MANIFEST_DIR")).join("pairing/java"))
    }
}

impl fmt::Debug for PairingRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingRuntime([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn relocation_uses_the_executable_directory_without_build_paths() {
        let parent = env::temp_dir();
        for directory in ["synthetic-first-install", "synthetic-relocated-install"] {
            let install = parent.join(directory);
            let runtime = PairingRuntime::beside(&install.join("teamy-broker.exe")).unwrap();
            assert_eq!(runtime.as_path(), install.join("pairing"));
            assert!(!format!("{runtime:?}").contains(directory));
        }
        drop(PairingRuntime::beside(Path::new("relative.exe")).unwrap_err());
    }

    #[test]
    fn availability_check_reports_only_safe_relative_missing_files() {
        let install = env::temp_dir().join(format!("teamy-runtime-check-{}", Uuid::new_v4()));
        fs::create_dir_all(&install).unwrap();
        let runtime = PairingRuntime::beside(&install.join("teamy-broker.exe")).unwrap();

        assert!(!runtime.is_available());
        let missing = runtime.missing_files();
        assert_eq!(missing.len(), REQUIRED_RUNTIME_FILES.len());
        assert!(missing.contains(&"pairing/build/ukey2-worker.jar"));
        assert!(
            missing
                .iter()
                .all(|item| item.starts_with("pairing/") && !item.contains("teamy-runtime-check"))
        );

        // Populate all but one jar and verify only the missing relative file is reported.
        for (subpath, _) in &REQUIRED_RUNTIME_FILES[..REQUIRED_RUNTIME_FILES.len() - 1] {
            let file = runtime.as_path().join(subpath);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"synthetic jar").unwrap();
        }
        assert!(!runtime.is_available());
        assert_eq!(
            runtime.missing_files(),
            vec![REQUIRED_RUNTIME_FILES.last().unwrap().1]
        );

        // Populate the final jar and confirm availability succeeds cleanly.
        let last = runtime
            .as_path()
            .join(REQUIRED_RUNTIME_FILES.last().unwrap().0);
        fs::create_dir_all(last.parent().unwrap()).unwrap();
        fs::write(&last, b"synthetic jar").unwrap();
        assert!(runtime.is_available());
        assert_eq!(runtime.missing_files(), [] as [&str; 0]);

        fs::remove_dir_all(&install).unwrap();
    }
}
