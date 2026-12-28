/// Process metadata captured from a Windows process snapshot for ancestry validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessSnapshotEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    /// Win32 `FILETIME` process creation time packed as a 64-bit integer when readable.
    pub creation_time: Option<u64>,
}
