use crate::broker::grants::ApprovalDuration;
use windows_sys::Win32::Foundation::RECT;

/// Computed DPI-scaled geometry for one segmented duration pill in the approval window.
#[derive(Clone)]
pub(crate) struct DurationPillLayout {
    pub duration: ApprovalDuration,
    pub rect: RECT,
    pub label: String,
}
