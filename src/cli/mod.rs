use crate::broker::dispatch;
use crate::sdk::Client;
use crate::terminal::TerminalLoggingHandle;
use tokio::runtime::Builder;
pub mod autostart;
pub mod cleanup;
pub mod command;
pub mod completion_policy;
pub mod config;
pub mod global_args;
pub mod grants;
pub mod log_format;
pub mod output;
pub(crate) mod output_policy;
pub mod phone;
pub mod preview;
pub mod purge;
pub mod serve;
pub mod setup;
pub mod sign;
pub mod sign_apk;
pub mod sign_tls;
pub mod signing_profile;
pub mod start;
pub mod status;
pub mod stop;
use arbitrary::Arbitrary;
pub use command::Command;
use facet::Facet;
use figue::FigueBuiltins;
use figue::{self as args};
use global_args::GlobalArgs;
use output::CliOutput;
use teamy_cancellation::CancellationToken;
/// Per-user Windows credential broker. Secrets are available only through the SDK's explicit acquisition API.
#[derive(Facet, Arbitrary, Debug)]
pub struct Cli {
    #[facet(flatten)]
    pub global_args: GlobalArgs,
    #[facet(flatten)]
    #[arbitrary(default)]
    pub builtins: FigueBuiltins,
    #[facet(args::subcommand)]
    pub command: Command,
}
impl PartialEq for Cli {
    fn eq(&self, other: &Self) -> bool {
        self.global_args == other.global_args && self.command == other.command
    }
}
impl Cli {
    /// # Errors
    ///
    /// Returns an error on invalid configuration, expired leases, denial, or failed I/O.
    pub fn invoke(self, cancellation: CancellationToken) -> eyre::Result<CliOutput> {
        self.invoke_with_client(cancellation, None)
    }

    pub(crate) fn invoke_with_client(
        self,
        cancellation: CancellationToken,
        client: Option<Client>,
    ) -> eyre::Result<CliOutput> {
        let terminal_logging =
            TerminalLoggingHandle::inactive(self.global_args.log_format.unwrap_or_default());
        self.invoke_with_client_and_logging(cancellation, client, &terminal_logging)
    }

    pub(crate) fn invoke_with_client_and_logging(
        self,
        cancellation: CancellationToken,
        client: Option<Client>,
        terminal_logging: &TerminalLoggingHandle,
    ) -> eyre::Result<CliOutput> {
        let _ = self
            .command
            .effective_output_format(self.global_args.output_format)?;
        tracing::info!(phase = "request", "Command startup");
        crate::bail_if_cancelled(&cancellation)?;
        let comparison = match &self.command {
            Command::Phone(args) => args.read_comparison(&cancellation)?,
            _ => None,
        };
        let threshold = self.command.elapsed_duration_warn_threshold();
        let request = self.command.into_request_with_comparison(comparison)?;
        crate::bail_if_cancelled(&cancellation)?;
        tracing::info!(phase = "runtime-create", "Command startup");
        let runtime = Builder::new_multi_thread().enable_all().build()?;
        tracing::info!(phase = "runtime-ready", "Command startup");
        let result = runtime.block_on(dispatch::invoke_with_client_and_logging(
            request,
            cancellation,
            client,
            terminal_logging,
        ))?;
        Ok(CliOutput::from_app_result(result, threshold))
    }
}
