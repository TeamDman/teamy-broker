use super::TerminalLogEntry;
use super::TerminalLogSnapshot;
use super::TerminalLogWriter;
use std::collections::VecDeque;
use std::io;
use std::io::Write;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Debug)]
struct State {
    next: u64,
    evicted: u64,
    truncated: u64,
    entries: VecDeque<TerminalLogEntry>,
}

/// Bounded log buffer connecting the tracing subscriber to an active inline Ratatui viewport.
#[derive(Clone, Debug)]
pub struct TerminalLogBuffer {
    state: Arc<Mutex<State>>,
    lock_failures: Arc<AtomicU64>,
    max_records: usize,
    max_record_bytes: usize,
}

impl TerminalLogBuffer {
    /// Construct a bounded buffer with explicit record count and per-record byte limits.
    ///
    /// # Errors
    /// Returns an error when either limit is zero.
    pub fn new(max_records: usize, max_record_bytes: usize) -> io::Result<Self> {
        if max_records == 0 || max_record_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "log limits must be nonzero",
            ));
        }
        Ok(Self {
            state: Arc::new(Mutex::new(State {
                next: 0,
                evicted: 0,
                truncated: 0,
                entries: VecDeque::new(),
            })),
            lock_failures: Arc::new(AtomicU64::new(0)),
            max_records,
            max_record_bytes,
        })
    }

    /// Read at most `limit` pending records without removing them until acknowledged.
    ///
    /// # Errors
    /// Returns an error if the buffer lock is poisoned.
    pub fn snapshot(&self, limit: usize) -> io::Result<TerminalLogSnapshot> {
        let state = self
            .state
            .lock()
            .map_err(|_poisoned| io::Error::other("terminal log buffer poisoned"))?;
        Ok(TerminalLogSnapshot {
            entries: state.entries.iter().take(limit).cloned().collect(),
            evicted: state.evicted,
            truncated: state.truncated,
            lock_failures: self.lock_failures.load(Ordering::Relaxed),
        })
    }

    /// Discard pending entries with sequence numbers up to and including `through`.
    ///
    /// # Errors
    /// Returns an error if the buffer lock is poisoned.
    pub fn acknowledge(&self, through: u64) -> io::Result<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_poisoned| io::Error::other("terminal log buffer poisoned"))?;
        while state
            .entries
            .front()
            .is_some_and(|entry| entry.sequence <= through)
        {
            state.entries.pop_front();
        }
        Ok(())
    }

    /// Replay pending records to `writer`, acknowledging each record only after flush succeeds.
    ///
    /// # Errors
    /// Returns an error on buffer lock poisoning or sink write/flush failure.
    pub fn replay(&self, mut writer: impl Write) -> io::Result<()> {
        for entry in self.snapshot(usize::MAX)?.entries {
            writer.write_all(entry.text.as_bytes())?;
            if !entry.text.ends_with('\n') {
                writer.write_all(b"\n")?;
            }
            writer.flush()?;
            self.acknowledge(entry.sequence)?;
        }
        Ok(())
    }

    pub(crate) const fn max_record_bytes(&self) -> usize {
        self.max_record_bytes
    }

    pub(crate) fn push(&self, bytes: &[u8], truncated: bool) {
        let Ok(mut state) = self.state.lock() else {
            self.lock_failures.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if state.entries.len() == self.max_records {
            state.entries.pop_front();
            state.evicted = state.evicted.saturating_add(1);
        }
        state.next = state.next.saturating_add(1);
        if truncated {
            state.truncated = state.truncated.saturating_add(1);
        }
        let sequence = state.next;
        state.entries.push_back(TerminalLogEntry {
            sequence,
            text: String::from_utf8_lossy(bytes).into_owned(),
            truncated,
        });
    }
}

impl Default for TerminalLogBuffer {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                next: 0,
                evicted: 0,
                truncated: 0,
                entries: VecDeque::new(),
            })),
            lock_failures: Arc::new(AtomicU64::new(0)),
            max_records: 512,
            max_record_bytes: 8192,
        }
    }
}

impl<'a> MakeWriter<'a> for TerminalLogBuffer {
    type Writer = TerminalLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TerminalLogWriter::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_record_eviction_and_byte_truncation_and_acknowledges_after_replay() {
        let buffer = TerminalLogBuffer::new(2, 8).unwrap();
        for msg in ["1234567890\n", "second\n", "third\n"] {
            let mut writer = buffer.make_writer();
            writer.write_all(msg.as_bytes()).unwrap();
        }
        let snapshot = buffer.snapshot(10).unwrap();
        assert_eq!(snapshot.evicted, 1);
        assert_eq!(snapshot.truncated, 1);
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(snapshot.entries[0].text, "second\n");
        assert_eq!(snapshot.entries[1].text, "third\n");

        let mut out = Vec::new();
        buffer.replay(&mut out).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "second\nthird\n");
        assert_eq!(buffer.snapshot(10).unwrap().entries, Vec::new());
    }
}
