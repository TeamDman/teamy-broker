pub mod acquire_request;
pub mod approval_attention_outcome;
pub mod approval_preview_disposition;
pub mod approval_preview_event;
pub mod approval_preview_event_kind;
pub mod approval_preview_result;
pub mod credential_context;
pub mod shared_preview_snapshot;
pub use shared_preview_snapshot::SharedPreviewSnapshot;
pub use shared_preview_snapshot::SharedPreviewState;
pub const SHARED_PREVIEW_CAPABILITY: &str = "shared-no-vault-preview-v1";
pub mod backend;
pub mod hello;
pub mod pairing_comparison;
pub mod phone_cosign_manifest_result;
pub mod phone_cosigner_info;
pub mod phone_status;
pub mod remembered_grant_detail;
pub mod remembered_grant_list;
pub mod remembered_grant_list_header;
pub mod remembered_grant_revoke_result;
pub mod remembered_grant_summary;
pub mod request;
pub mod response;
pub mod sensitivity_tier;
pub mod sign_artifact_request;
pub mod sign_artifact_result;
pub mod sign_tls_request;
pub mod sign_tls_result;
pub mod signed_update_manifest;
pub mod signing_context;
pub mod status;
pub use phone_cosign_manifest_result::PhoneCosignManifestResult;
pub use phone_cosigner_info::PhoneCosignerInfo;
pub use phone_status::PhoneStatus;
pub use remembered_grant_detail::RememberedGrantDetail;
pub use remembered_grant_list::RememberedGrantList;
pub use remembered_grant_list_header::RememberedGrantListHeader;
pub use remembered_grant_revoke_result::RememberedGrantRevokeResult;
pub use remembered_grant_summary::RememberedGrantSummary;
pub mod stop_reason;
pub mod wire;
pub use approval_attention_outcome::ApprovalAttentionOutcome;
pub use approval_preview_disposition::ApprovalPreviewDisposition;
pub use approval_preview_event::ApprovalPreviewEvent;
pub use approval_preview_event_kind::ApprovalPreviewEventKind;
pub use approval_preview_result::ApprovalPreviewResult;
pub const APPROVAL_PREVIEW_CAPABILITY: &str = "approval-preview-v2";
pub const VARIABLE_LEASE_CAPABILITY: &str = "variable-lease-duration-v1";
pub const REMEMBERED_GRANTS_CAPABILITY: &str = "remembered-grants-v1";
pub const SIGN_ARTIFACT_CAPABILITY: &str = "sign-artifact-v1";
pub const SIGN_TLS_CAPABILITY: &str = "sign-tls-v1";
pub const PHONE_COSIGN_CAPABILITY: &str = "phone-cosign-v1";
pub mod approval_presentation_outcome;
pub use acquire_request::AcquireRequest;
pub use approval_presentation_outcome::ApprovalPresentationOutcome;
pub use backend::Backend;
pub use hello::Hello;
pub use request::Request;
pub use response::Response;
pub use sensitivity_tier::SensitivityTier;
pub use sign_artifact_request::SignArtifactRequest;
pub use sign_artifact_result::SignArtifactResult;
pub use sign_tls_request::SignTlsRequest;
pub use sign_tls_result::SignTlsResult;
pub use signed_update_manifest::SignedUpdateManifest;
pub use signing_context::SigningContext;
pub use status::Status;
pub const VERSION: u32 = 2;
/// Default initial lifetime of an approval dialog before any user extension.
pub const APPROVAL_DIALOG_TIMEOUT_SECONDS: u64 = 60;
/// Additional time granted each time the desktop user activates `+30s`.
pub const APPROVAL_DIALOG_EXTENSION_STEP_SECONDS: u64 = 30;
/// Hard upper bound on total approval dialog lifetime including all `+30s` extensions.
pub const APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS: u64 = 300;
/// Phone approval window when the encrypted PFX is already cached on desktop (passphrase-only supply).
pub const SIGNING_APPROVAL_CACHED_TIMEOUT_SECONDS: u64 = 120;
/// Phone approval window when cold-cache signing requires supplying both encrypted PFX base64 and passphrase.
pub const SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS: u64 = 180;
/// Default single-use active lease duration (15 minutes).
pub const LEASE_MILLIS: u64 = 900_000;
/// Maximum bounded duration of a single active cached lease (24 hours).
pub const MAX_LEASE_MILLIS: u64 = 24 * 60 * 60 * 1_000;
/// Maximum allowed remembered consent duration for standard secrets (7 days).
pub const MAX_REMEMBER_DURATION_SECS: u64 = 7 * 24 * 60 * 60;
/// Maximum allowed remembered consent duration for Tier 2 app & script signing (4 hours).
pub const MAX_APP_SIGNING_DURATION_SECS: u64 = 4 * 60 * 60;
/// Maximum allowed remembered consent duration for Tier 1 privileged service updates (30 minutes).
pub const MAX_SERVICE_UPDATE_DURATION_SECS: u64 = 30 * 60;
/// Maximum number of persisted remembered consent grants.
pub const MAX_REMEMBERED_GRANTS: usize = 256;
pub const MAX_SECRET: usize = 4096;
/// Maximum wire frame size for a base64-encoded encrypted PKCS#12/PFX blob supplied over TLS 1.3.
pub const MAX_SIGNING_PFX_BASE64: usize = 24 * 1024;
pub const CAPABILITIES: &[&str] = &[
    "typed-acquisition-errors-v1",
    "fixed-15-minute-lease",
    "memory",
    "windows-credential-manager",
    "well-known-file",
    "validate",
    "purge",
    "stop",
];

pub mod failure_kind;
pub use failure_kind::FailureKind;
