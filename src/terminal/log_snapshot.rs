use super::TerminalLogEntry;

/// Bounded snapshot of pending terminal log entries plus cumulative loss counts.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TerminalLogSnapshot {
    pub entries: Vec<TerminalLogEntry>,
    pub evicted: u64,
    pub truncated: u64,
    pub lock_failures: u64,
}
