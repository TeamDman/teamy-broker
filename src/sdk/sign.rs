use super::Client;
use crate::protocol::FailureKind;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::SIGN_ARTIFACT_CAPABILITY;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignArtifactResult;
use crate::protocol::wire;
use tokio::time::timeout;

impl Client {
    /// Request broker-internal Authenticode signing of a local artifact.
    ///
    /// Raw private key bytes never cross the IPC pipe; only non-secret verification metadata
    /// is returned after the broker validates, signs, and shreds ephemeral key material.
    ///
    /// # Errors
    /// Fails on invalid request metadata, missing capability, denial, timeout, or signing failure.
    pub async fn sign_artifact(
        &self,
        request: SignArtifactRequest,
    ) -> eyre::Result<SignArtifactResult> {
        request.validate()?;
        timeout(self.request_timeout, async {
            let mut pipe = self.connect(true, Some(SIGN_ARTIFACT_CAPABILITY)).await?;
            wire::write(&mut pipe, &Request::control("sign-artifact", None)).await?;
            wire::write(&mut pipe, &request).await?;
            let reply: Response = wire::read(&mut pipe)
                .await
                .map_err(|_redacted_error| eyre::Report::new(FailureKind::RequestFailed))?;
            if reply.code != "signed" {
                return Err(reply.failure.unwrap_or(FailureKind::RequestFailed).into());
            }
            eyre::ensure!(reply.failure.is_none(), "invalid signed response");
            wire::read(&mut pipe)
                .await
                .map_err(|_redacted_error| eyre::Report::new(FailureKind::RequestFailed))
        })
        .await
        .map_err(|_redacted_error| eyre::Report::new(FailureKind::RequestTimedOut))?
    }
}
