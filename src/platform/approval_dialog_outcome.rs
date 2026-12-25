use crate::broker::grants::ApprovalDuration;
use crate::protocol::ApprovalPreviewResult;

/// Internal outcome returned by the native Win32 approval window, pairing preview diagnostics
/// with the user's selected consent duration (always `Once15m` unless explicitly approved).
#[derive(Debug)]
pub(crate) struct ApprovalDialogOutcome {
    pub preview: ApprovalPreviewResult,
    pub duration: ApprovalDuration,
}
