/// One OS-verified process entry in a caller's process ancestry tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerProcessNode {
    pub pid: u32,
    pub name: String,
}
