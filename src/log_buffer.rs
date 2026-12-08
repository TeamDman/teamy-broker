use std::fmt;
use std::io;
use std::io::Write;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::writer::BoxMakeWriter;

const MAX_LOG_BUFFER_BYTES: usize = 256 * 1024;

/// Global bounded in-memory log buffer replayed when the user clicks "Show logs" in the tray.
pub static LOG_BUFFER: LazyLock<LogBuffer> = LazyLock::new(LogBuffer::default);

/// Thread-safe bounded byte buffer capturing non-secret diagnostic logs for on-demand replay.
#[derive(Debug, Clone)]
pub struct LogBuffer {
    inner: Arc<Mutex<Vec<u8>>>,
    max_bytes: usize,
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::with_capacity_limit(MAX_LOG_BUFFER_BYTES)
    }
}

impl LogBuffer {
    #[must_use]
    pub fn with_capacity_limit(max_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Vec::new())),
            max_bytes: max_bytes.max(64),
        }
    }

    /// Write the buffered log lines into `writer`, framed with replay markers.
    ///
    /// # Errors
    /// Returns any I/O error emitted by `writer`.
    pub fn replay(&self, writer: &mut impl Write) -> io::Result<()> {
        let snapshot = self.inner.lock().map_or_else(
            |poisoned| poisoned.into_inner().clone(),
            |guard| guard.clone(),
        );
        writeln!(writer, "=== Previous Logs ===")?;
        writer.write_all(&snapshot)?;
        if !snapshot.is_empty() && !snapshot.ends_with(b"\n") {
            writeln!(writer)?;
        }
        writeln!(writer, "=== End of Previous Logs ===")?;
        writer.flush()
    }

    fn append(&self, bytes: &[u8]) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if bytes.len() >= self.max_bytes {
            let start = bytes.len() - self.max_bytes;
            let trimmed = advance_past_partial_line(&bytes[start..]);
            guard.clear();
            guard.extend_from_slice(trimmed);
            return;
        }
        guard.extend_from_slice(bytes);
        if guard.len() > self.max_bytes {
            let excess = guard.len() - self.max_bytes;
            let mut drop_len = excess;
            if let Some(newline_offset) = guard[excess..].iter().position(|byte| *byte == b'\n') {
                drop_len = excess + newline_offset + 1;
            }
            let limit = drop_len.min(guard.len());
            guard.drain(..limit);
        }
    }
}

fn advance_past_partial_line(slice: &[u8]) -> &[u8] {
    slice
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(slice, |index| &slice[index + 1..])
}

impl Write for LogBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.append(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogBuffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Tees formatted log records into [`LogBuffer`] first, then best-effort to a secondary writer.
///
/// Detached or broken stderr pipes must never abort multi-chunk tracing writes into the buffer.
pub struct BufferedTeeMakeWriter {
    buffer: LogBuffer,
    secondary: BoxMakeWriter,
}

impl fmt::Debug for BufferedTeeMakeWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BufferedTeeMakeWriter")
            .field("buffer", &self.buffer)
            .finish_non_exhaustive()
    }
}

impl BufferedTeeMakeWriter {
    #[must_use]
    pub fn new(buffer: LogBuffer, secondary: BoxMakeWriter) -> Self {
        Self { buffer, secondary }
    }
}

/// Active writer produced by [`BufferedTeeMakeWriter`].
pub struct BufferedTeeWriter<'a> {
    buffer: LogBuffer,
    secondary: Box<dyn Write + 'a>,
}

impl fmt::Debug for BufferedTeeWriter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BufferedTeeWriter")
            .field("buffer", &self.buffer)
            .finish_non_exhaustive()
    }
}

impl Write for BufferedTeeWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.append(buf);
        let _ = self.secondary.write_all(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let _ = self.secondary.flush();
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for BufferedTeeMakeWriter {
    type Writer = BufferedTeeWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        BufferedTeeWriter {
            buffer: self.buffer.clone(),
            secondary: Box::new(self.secondary.make_writer()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "detached stderr"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "detached stderr"))
        }
    }

    #[test]
    fn replay_frames_buffered_logs_and_bounds_memory_on_line_boundaries() {
        let mut buffer = LogBuffer::with_capacity_limit(80);
        for index in 0..10 {
            writeln!(buffer, "event-{index:02}: broker ready").unwrap();
        }
        let mut out = Vec::new();
        buffer.replay(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("=== Previous Logs ===\n"));
        assert!(text.ends_with("=== End of Previous Logs ===\n"));
        assert!(text.contains("event-09: broker ready"));
        assert!(!text.contains("event-00: broker ready"));
        let inner_len = buffer.inner.lock().unwrap().len();
        assert!(inner_len <= 80);
    }

    #[test]
    fn buffered_tee_captures_complete_records_when_secondary_stderr_fails() {
        let buffer = LogBuffer::with_capacity_limit(512);
        let tee = BufferedTeeMakeWriter::new(buffer.clone(), BoxMakeWriter::new(|| FailingWriter));
        let mut writer = tee.make_writer();
        write!(writer, "part-1 ").unwrap();
        writeln!(writer, "part-2").unwrap();
        writer.flush().unwrap();

        let mut out = Vec::new();
        buffer.replay(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("part-1 part-2\n"));
    }
}
