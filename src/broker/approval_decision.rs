use super::grants::ApprovalDuration;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::sync::Arc;
use zeroize::Zeroizing;
pub enum ApprovalDecision {
    Denied,
    DesktopRead(ApprovalDuration),
    Supplied {
        bytes: Zeroizing<Vec<u8>>,
        duration: ApprovalDuration,
    },
    SuppliedSigning {
        passphrase: Zeroizing<Vec<u8>>,
        pfx_base64: Option<Zeroizing<Vec<u8>>>,
        duration: ApprovalDuration,
    },
    Shared(Arc<super::shared_preview::SharedPreview>),
}
impl Debug for ApprovalDecision {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("ApprovalDecision([redacted])")
    }
}
