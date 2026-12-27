use crate::protocol::PhoneCosignManifestResult;

/// Terminal outcome of an active phone hardware update co-signing request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CosignOutcome {
    Approved(PhoneCosignManifestResult),
    Denied,
    Cancelled,
    TimedOut,
}
