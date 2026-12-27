use facet::Facet;

/// Public registration state for the enrolled phone's Android Keystore ECDSA P-256 update co-signer.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
#[facet(deny_unknown_fields)]
pub struct PhoneCosignerInfo {
    pub paired: bool,
    pub registered: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub spki_b64: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub spki_sha256: Option<String>,
}
