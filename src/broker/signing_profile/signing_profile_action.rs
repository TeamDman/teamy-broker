use super::SigningProfileUpdate;

/// Typed signing-profile management operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigningProfileAction {
    Show,
    Set(Box<SigningProfileUpdate>),
    Clear,
}
