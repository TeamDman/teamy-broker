use super::TerminalLogBuffer;
use super::TerminalLogSnapshot;
use crate::cli::log_format::LogFormat;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

/// Shared handle connecting the human `stderr` tracing sink to an active inline Ratatui viewport.
#[derive(Clone, Debug)]
pub struct TerminalLoggingHandle {
    buffer: TerminalLogBuffer,
    active: Arc<AtomicBool>,
    log_format: LogFormat,
}

impl TerminalLoggingHandle {
    #[must_use]
    pub fn inactive(log_format: LogFormat) -> Self {
        Self {
            buffer: TerminalLogBuffer::default(),
            active: Arc::new(AtomicBool::new(false)),
            log_format,
        }
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Release);
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    #[must_use]
    pub const fn log_format(&self) -> LogFormat {
        self.log_format
    }

    pub(crate) fn active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.active)
    }

    pub(crate) fn buffer(&self) -> TerminalLogBuffer {
        self.buffer.clone()
    }

    /// Snapshot pending buffered records without acknowledging them.
    ///
    /// # Errors
    /// Returns an error if the underlying log buffer lock is poisoned.
    pub fn snapshot(&self, limit: usize) -> io::Result<TerminalLogSnapshot> {
        self.buffer.snapshot(limit)
    }

    /// Acknowledge records up to `through` after they have been printed above the inline viewport.
    ///
    /// # Errors
    /// Returns an error if the underlying log buffer lock is poisoned.
    pub fn acknowledge(&self, through: u64) -> io::Result<()> {
        self.buffer.acknowledge(through)
    }

    /// Replay any remaining buffered records directly to `stderr` after the inline viewport closes.
    ///
    /// # Errors
    /// Returns an error if reading the buffer or writing/flushing `stderr` fails.
    pub fn flush_remaining_to_stderr(&self) -> io::Result<()> {
        let stderr = io::stderr();
        self.buffer.replay(stderr.lock())
    }
}
