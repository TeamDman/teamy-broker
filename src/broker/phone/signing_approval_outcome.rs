use crate::broker::grants::ApprovalDuration;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use zeroize::Zeroizing;

/// Terminal outcome of an active `sign-artifact-v1` shared desktop/phone approval request.
pub enum SigningApprovalOutcome {
    DesktopRead(ApprovalDuration),
    Supplied {
        passphrase: Zeroizing<Vec<u8>>,
        pfx_base64: Option<Zeroizing<Vec<u8>>>,
        duration: ApprovalDuration,
    },
    Denied,
    TimedOut,
    Cancelled,
}

impl Debug for SigningApprovalOutcome {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::DesktopRead(duration) => f.debug_tuple("DesktopRead").field(duration).finish(),
            Self::Supplied {
                pfx_base64,
                duration,
                ..
            } => f
                .debug_struct("Supplied")
                .field("has_pfx", &pfx_base64.is_some())
                .field("duration", duration)
                .finish(),
            Self::Denied => f.write_str("Denied"),
            Self::TimedOut => f.write_str("TimedOut"),
            Self::Cancelled => f.write_str("Cancelled"),
        }
    }
}
