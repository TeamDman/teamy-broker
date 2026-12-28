use super::caller_process_node::CallerProcessNode;
use super::process_snapshot_entry::ProcessSnapshotEntry;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::mem;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::CreateToolhelp32Snapshot;
use windows::Win32::System::Diagnostics::ToolHelp::PROCESSENTRY32W;
use windows::Win32::System::Diagnostics::ToolHelp::Process32FirstW;
use windows::Win32::System::Diagnostics::ToolHelp::Process32NextW;
use windows::Win32::System::Diagnostics::ToolHelp::TH32CS_SNAPPROCESS;
use windows::Win32::System::Threading::GetProcessTimes;
use windows::Win32::System::Threading::OpenProcess;
use windows::Win32::System::Threading::PROCESS_NAME_WIN32;
use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
use windows::Win32::System::Threading::QueryFullProcessImageNameW;
use windows::core::Owned;
use windows::core::PWSTR;

/// Upper bound on ancestor hops walked when assembling a caller process chain.
pub const MAX_ANCESTRY_HOPS: usize = 12;

/// OS-verified process ancestry tree ordered from root ancestor to leaf caller process.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CallerProcessTree {
    pub nodes: Vec<CallerProcessNode>,
}

impl CallerProcessTree {
    /// Returns an empty ancestry tree when no process context was captured.
    #[must_use]
    pub const fn empty() -> Self {
        Self { nodes: Vec::new() }
    }

    /// Captures the OS-verified ancestry chain ending at `leaf_pid` using Toolhelp32 and
    /// per-process creation-time validation to reject recycled PIDs.
    #[must_use]
    pub fn capture(leaf_pid: u32) -> Self {
        if leaf_pid == 0 {
            return Self::empty();
        }
        let Some(mut snapshot) = capture_process_snapshot() else {
            return Self::empty();
        };
        if !snapshot.contains_key(&leaf_pid) {
            return Self::empty();
        }
        enrich_chain_metadata(leaf_pid, &mut snapshot);
        Self::from_snapshot(leaf_pid, &snapshot)
    }

    /// Builds a validated root-to-leaf ancestry tree from a captured process snapshot.
    ///
    /// Links `parent -> child` only when both creation timestamps are known and
    /// `parent_creation_time <= child_creation_time`, stopping cleanly on PID reuse,
    /// cycles, missing parents, or [`MAX_ANCESTRY_HOPS`].
    #[must_use]
    pub(crate) fn from_snapshot(
        leaf_pid: u32,
        snapshot: &HashMap<u32, ProcessSnapshotEntry>,
    ) -> Self {
        let Some(mut current) = snapshot.get(&leaf_pid) else {
            return Self::empty();
        };

        let mut visited = HashSet::with_capacity(MAX_ANCESTRY_HOPS);
        visited.insert(current.pid);

        let mut reversed = Vec::with_capacity(MAX_ANCESTRY_HOPS);
        reversed.push(CallerProcessNode {
            pid: current.pid,
            name: sanitize_process_name(&current.name),
        });

        while reversed.len() < MAX_ANCESTRY_HOPS {
            let parent_pid = current.parent_pid;
            if parent_pid == 0 || parent_pid == current.pid || !visited.insert(parent_pid) {
                break;
            }
            let Some(parent) = snapshot.get(&parent_pid) else {
                break;
            };
            let verified_lineage = match (parent.creation_time, current.creation_time) {
                (Some(parent_created), Some(child_created)) => parent_created <= child_created,
                _ => false,
            };
            if !verified_lineage {
                break;
            }
            reversed.push(CallerProcessNode {
                pid: parent.pid,
                name: sanitize_process_name(&parent.name),
            });
            current = parent;
        }

        reversed.reverse();
        Self { nodes: reversed }
    }

    /// Formats the ancestry chain for display in the desktop approval dialog, e.g.
    /// `explorer.exe › Antigravity.exe › pwsh.exe › teamy-broker.exe (PID 42718)`.
    #[must_use]
    pub fn format_chain(&self) -> Option<String> {
        let leaf = self.nodes.last()?;
        let mut formatted = String::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if index > 0 {
                formatted.push_str(" \u{203a} ");
            }
            formatted.push_str(&node.name);
        }
        let _ = write!(formatted, " (PID {})", leaf.pid);
        Some(formatted)
    }

    /// Formats every node with its PID, e.g.
    /// `explorer.exe (4120) › Antigravity.exe (19844) › pwsh.exe (31020) › teamy-broker.exe (42718)`.
    #[must_use]
    pub fn format_with_all_pids(&self) -> Option<String> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut formatted = String::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if index > 0 {
                formatted.push_str(" \u{203a} ");
            }
            let _ = write!(formatted, "{} ({})", node.name, node.pid);
        }
        Some(formatted)
    }
}

fn capture_process_snapshot() -> Option<HashMap<u32, ProcessSnapshotEntry>> {
    // SAFETY: requests a read-only snapshot of current system processes.
    let raw_snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    // SAFETY: `CreateToolhelp32Snapshot` returned a valid owned snapshot handle to close on drop.
    let snapshot: Owned<HANDLE> = unsafe { Owned::new(raw_snapshot) };

    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(mem::size_of::<PROCESSENTRY32W>()).ok()?,
        ..PROCESSENTRY32W::default()
    };

    // SAFETY: `*snapshot` is a valid live Toolhelp32 handle and `entry.dwSize` is initialized.
    if unsafe { Process32FirstW(*snapshot, &raw mut entry) }.is_err() {
        return None;
    }

    let mut processes = HashMap::new();
    loop {
        let name = utf16_nul_terminated(&entry.szExeFile);
        processes.insert(
            entry.th32ProcessID,
            ProcessSnapshotEntry {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                name,
                creation_time: None,
            },
        );
        // SAFETY: `*snapshot` is a valid live Toolhelp32 handle and `entry` is writable.
        if unsafe { Process32NextW(*snapshot, &raw mut entry) }.is_err() {
            break;
        }
    }
    Some(processes)
}

fn enrich_chain_metadata(leaf_pid: u32, snapshot: &mut HashMap<u32, ProcessSnapshotEntry>) {
    let mut visited = HashSet::with_capacity(MAX_ANCESTRY_HOPS);
    let mut current_pid = leaf_pid;

    for _ in 0..MAX_ANCESTRY_HOPS {
        if current_pid == 0 || !visited.insert(current_pid) {
            break;
        }
        let Some(parent_pid) = snapshot.get(&current_pid).map(|entry| entry.parent_pid) else {
            break;
        };
        let (creation_time, image_basename) = query_process_identity(current_pid);
        if let Some(entry) = snapshot.get_mut(&current_pid) {
            entry.creation_time = creation_time;
            if let Some(basename) = image_basename {
                entry.name = basename;
            }
        }
        if parent_pid == current_pid {
            break;
        }
        current_pid = parent_pid;
    }
}

fn query_process_identity(pid: u32) -> (Option<u64>, Option<String>) {
    // SAFETY: requests least-privilege query access to inspect process creation time and image name.
    let Ok(raw_process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return (None, None);
    };
    // SAFETY: `OpenProcess` succeeded and returned an owned process handle to close on drop.
    let process: Owned<HANDLE> = unsafe { Owned::new(raw_process) };

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: `*process` is a live handle with `PROCESS_QUERY_LIMITED_INFORMATION` and all outputs are writable.
    let creation_time = unsafe {
        GetProcessTimes(
            *process,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()
    .map(|()| filetime_to_u64(creation));

    let mut path_buf = [0_u16; 1024];
    let mut path_len = u32::try_from(path_buf.len()).unwrap_or(0);
    // SAFETY: `*process` is a live handle and `path_buf` provides `path_len` UTF-16 code units.
    let image_basename = unsafe {
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path_buf.as_mut_ptr()),
            &raw mut path_len,
        )
    }
    .ok()
    .and_then(|()| {
        let len = usize::try_from(path_len).ok()?.min(path_buf.len());
        if len == 0 {
            return None;
        }
        let full_path = String::from_utf16_lossy(&path_buf[..len]);
        extract_basename(&full_path)
    });

    (creation_time, image_basename)
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn utf16_nul_terminated(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn extract_basename(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let basename = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    (!basename.is_empty()).then(|| basename.to_owned())
}

fn sanitize_process_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(128)
        .collect();
    if cleaned.is_empty() {
        "unknown".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    fn entry(
        pid: u32,
        parent_pid: u32,
        name: &str,
        creation_time: Option<u64>,
    ) -> ProcessSnapshotEntry {
        ProcessSnapshotEntry {
            pid,
            parent_pid,
            name: name.into(),
            creation_time,
        }
    }

    fn map(entries: Vec<ProcessSnapshotEntry>) -> HashMap<u32, ProcessSnapshotEntry> {
        entries.into_iter().map(|item| (item.pid, item)).collect()
    }

    #[test]
    fn builds_root_to_leaf_chain_and_formats_cleanly() {
        let snapshot = map(vec![
            entry(4120, 900, "explorer.exe", Some(100)),
            entry(19844, 4120, "Antigravity.exe", Some(200)),
            entry(31020, 19844, "pwsh.exe", Some(300)),
            entry(42718, 31020, "teamy-broker.exe", Some(400)),
        ]);

        let tree = CallerProcessTree::from_snapshot(42718, &snapshot);
        assert_eq!(
            tree.nodes,
            vec![
                CallerProcessNode {
                    pid: 4120,
                    name: "explorer.exe".into(),
                },
                CallerProcessNode {
                    pid: 19844,
                    name: "Antigravity.exe".into(),
                },
                CallerProcessNode {
                    pid: 31020,
                    name: "pwsh.exe".into(),
                },
                CallerProcessNode {
                    pid: 42718,
                    name: "teamy-broker.exe".into(),
                },
            ]
        );
        assert_eq!(
            tree.format_chain().as_deref(),
            Some(
                "explorer.exe \u{203a} Antigravity.exe \u{203a} pwsh.exe \u{203a} teamy-broker.exe (PID 42718)"
            )
        );
        assert_eq!(
            tree.format_with_all_pids().as_deref(),
            Some(
                "explorer.exe (4120) \u{203a} Antigravity.exe (19844) \u{203a} pwsh.exe (31020) \u{203a} teamy-broker.exe (42718)"
            )
        );
    }

    #[test]
    fn rejects_recycled_parent_pid_when_parent_started_after_child() {
        let snapshot = map(vec![
            entry(4120, 1, "unrelated-recycled.exe", Some(999)),
            entry(31020, 4120, "pwsh.exe", Some(300)),
            entry(42718, 31020, "teamy-broker.exe", Some(400)),
        ]);

        let tree = CallerProcessTree::from_snapshot(42718, &snapshot);
        assert_eq!(
            tree.format_chain().as_deref(),
            Some("pwsh.exe \u{203a} teamy-broker.exe (PID 42718)")
        );
    }

    #[test]
    fn halts_cleanly_when_creation_time_cannot_be_verified() {
        let snapshot = map(vec![
            entry(100, 0, "unreadable-parent.exe", None),
            entry(200, 100, "child.exe", Some(500)),
        ]);

        let tree = CallerProcessTree::from_snapshot(200, &snapshot);
        assert_eq!(tree.format_chain().as_deref(), Some("child.exe (PID 200)"));
    }

    #[test]
    fn breaks_cycles_and_enforces_twelve_hop_cap() {
        // Direct cycle: 10 -> 20 -> 10
        let cyclic = map(vec![
            entry(10, 20, "a.exe", Some(100)),
            entry(20, 10, "b.exe", Some(100)),
        ]);
        let tree = CallerProcessTree::from_snapshot(20, &cyclic);
        assert_eq!(tree.nodes.len(), 2);
        assert_eq!(
            tree.format_chain().as_deref(),
            Some("a.exe \u{203a} b.exe (PID 20)")
        );

        // Self-parent
        let self_parent = map(vec![entry(42, 42, "self.exe", Some(100))]);
        let self_tree = CallerProcessTree::from_snapshot(42, &self_parent);
        assert_eq!(self_tree.nodes.len(), 1);

        // Deep 20-hop chain is capped at MAX_ANCESTRY_HOPS (12)
        let mut deep_entries = Vec::new();
        for pid in 1_u32..=20 {
            deep_entries.push(entry(
                pid,
                pid - 1,
                &format!("proc-{pid}.exe"),
                Some(u64::from(pid) * 10),
            ));
        }
        let deep_tree = CallerProcessTree::from_snapshot(20, &map(deep_entries));
        assert_eq!(deep_tree.nodes.len(), MAX_ANCESTRY_HOPS);
        assert_eq!(deep_tree.nodes.first().unwrap().pid, 9);
        assert_eq!(deep_tree.nodes.last().unwrap().pid, 20);
    }

    #[test]
    fn captures_current_test_process_cleanly() {
        let pid = process::id();
        let tree = CallerProcessTree::capture(pid);
        assert_eq!(tree.nodes.last().map(|node| node.pid), Some(pid));
        assert!(
            tree.format_chain()
                .unwrap()
                .ends_with(&format!("(PID {pid})"))
        );
    }

    #[test]
    fn handles_missing_leaf_and_extracts_basename() {
        assert_eq!(
            CallerProcessTree::from_snapshot(999, &HashMap::new()),
            CallerProcessTree::empty()
        );
        assert_eq!(CallerProcessTree::empty().format_chain(), None);
        assert_eq!(
            extract_basename(r"C:\Program Files\Example\app.exe").as_deref(),
            Some("app.exe")
        );
    }
}
