/// One retained human-formatted tracing record, identified sequentially within its buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalLogEntry {
    pub sequence: u64,
    pub text: String,
    pub truncated: bool,
}
