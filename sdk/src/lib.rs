//! Thin SDK: protocol + local IPC + lease-aware secret handoff. No op, dialogs, tracing subscriber, or CLI.
#[cfg(not(windows))]
compile_error!("teamy-broker V1 supports Windows only");
#[path = "../../src/paths/mod.rs"]
pub(crate) mod paths;
pub mod platform;
#[path = "../../src/protocol/mod.rs"]
pub mod protocol;
#[path = "../../src/sdk/mod.rs"]
mod sdk;
pub use sdk::AcquireRequest;
pub use sdk::Backend;
pub use sdk::Client;
pub use sdk::FailureKind;
pub use sdk::PhoneCosignManifestResult;
pub use sdk::PhoneCosignerInfo;
pub use sdk::RememberedGrantDetail;
pub use sdk::RememberedGrantList;
pub use sdk::RememberedGrantRevokeResult;
pub use sdk::RememberedGrantSummary;
pub use sdk::Secret;
pub use sdk::SensitivityTier;
pub use sdk::SetupError;
pub use sdk::SignArtifactRequest;
pub use sdk::SignArtifactResult;
pub use sdk::SignTlsRequest;
pub use sdk::SignTlsResult;
pub use sdk::SignedUpdateManifest;
pub use sdk::Status;
pub use sdk::resolve_provider;
