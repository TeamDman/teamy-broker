use std::fs;
use std::path::Path;
use std::path::PathBuf;

/// RAII cleanup guard for an intermediate staged output file that deletes the file on drop
/// unless explicitly disarmed after atomic replacement succeeds.
#[derive(Debug)]
pub(super) struct TempOutputGuard {
    path: Option<PathBuf>,
}

impl TempOutputGuard {
    #[must_use]
    pub(super) const fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    #[must_use]
    pub(super) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(super) fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempOutputGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}
