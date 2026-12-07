/// Resolve exactly one explicit consumer provider. Even equal CLI and environment values conflict.
/// # Errors
///
/// Returns an error on invalid configuration, expired leases, denial, or failed I/O.
pub fn resolve_provider(
    cli: Option<&str>,
    environment: Option<&str>,
) -> eyre::Result<&'static str> {
    let selected = match (cli, environment) {
        (Some(_), Some(_)) => {
            return Err(eyre::eyre!("CLI and environment both select a provider"));
        }
        (None, None) => return Err(eyre::eyre!("an explicit provider is required")),
        (Some(value), None) | (None, Some(value)) => value,
    };
    match selected {
        "teamy-broker" => Ok("teamy-broker"),
        "windows-credential-manager" => Ok("windows-credential-manager"),
        "well-known-file" => Ok("well-known-file"),
        _ => Err(eyre::eyre!("invalid explicit provider")),
    }
}
