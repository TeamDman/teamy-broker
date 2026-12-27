use crate::broker::phone::config::phone_config_request::PhoneConfigRequest;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum PhoneConfigCommand {
    /// Show local profile readiness; private values require --show-values and the URI requires --connection-string.
    Show(super::show::PhoneConfigShowArgs),
    /// Validate the local profile and Java executable without connecting or changing trust.
    Validate(super::validate::PhoneConfigValidateArgs),
}

impl PhoneConfigCommand {
    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        match self {
            Self::Show(args) => args.json,
            Self::Validate(args) => args.json,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Show(_) => "phone-config-show",
            Self::Validate(_) => "phone-config-validate",
        }
    }

    /// # Errors
    /// Rejects relative application homes before touching disk.
    pub fn into_request(self) -> eyre::Result<PhoneConfigRequest> {
        match self {
            Self::Show(args) => args.into_request(),
            Self::Validate(args) => args.into_request(),
        }
    }
}
