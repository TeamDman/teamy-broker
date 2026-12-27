use super::StderrRouterWriter;
use super::TerminalLogBuffer;
use super::TerminalLogWriter;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::writer::BoxMakeWriter;

/// Routes tracing output to `stderr` normally, or into [`TerminalLogBuffer`] while an inline
/// Ratatui viewport owns the terminal.
pub struct StderrRouterMakeWriter {
    active: Arc<AtomicBool>,
    buffer: TerminalLogBuffer,
    secondary: BoxMakeWriter,
}

impl StderrRouterMakeWriter {
    #[must_use]
    pub fn new(
        active: Arc<AtomicBool>,
        buffer: TerminalLogBuffer,
        secondary: BoxMakeWriter,
    ) -> Self {
        Self {
            active,
            buffer,
            secondary,
        }
    }
}

impl fmt::Debug for StderrRouterMakeWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StderrRouterMakeWriter")
            .field("active", &self.active.load(Ordering::Relaxed))
            .field("buffer", &self.buffer)
            .finish_non_exhaustive()
    }
}

impl<'a> MakeWriter<'a> for StderrRouterMakeWriter {
    type Writer = StderrRouterWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        if self.active.load(Ordering::Acquire) {
            StderrRouterWriter::Buffered(TerminalLogWriter::new(self.buffer.clone()))
        } else {
            StderrRouterWriter::Direct(Box::new(self.secondary.make_writer()))
        }
    }
}
