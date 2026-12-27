use crate::protocol::FailureKind;
use crate::protocol::Hello;
use crate::protocol::Response;
use crate::protocol::SIGN_ARTIFACT_CAPABILITY;
use crate::protocol::SignArtifactRequest;
use crate::protocol::wire;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::time;

pub(super) async fn execute(
    pipe: &mut NamedPipeServer,
    engine: &Arc<super::engine::Engine>,
    peer: &Hello,
) -> eyre::Result<()> {
    eyre::ensure!(
        peer.capabilities
            .iter()
            .any(|cap| cap == SIGN_ARTIFACT_CAPABILITY),
        "sign-artifact capability required"
    );
    let sign_request: SignArtifactRequest =
        time::timeout(Duration::from_secs(5), wire::read(pipe)).await??;
    if sign_request.validate().is_err() {
        return wire::write(pipe, &Response::failure(FailureKind::RequestFailed)).await;
    }
    let pid = super::server::peer_pid(pipe)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let _guard = super::cancel_guard::CancelGuard(Arc::clone(&cancel));
    let signing = engine.sign_artifact(sign_request, pid, cancel);
    // Client EOF, request timeout, or shutdown drops the future and cancels pending work.
    let outcome = tokio::select! {
        result = time::timeout(Duration::from_secs(185), signing) => {
            result.unwrap_or_else(|_redacted| Err(FailureKind::RequestTimedOut.into()))
        }
        _ = pipe.read_u8() => return Ok(()),
    };
    match outcome {
        Ok(result) => {
            wire::write(pipe, &Response::code("signed")).await?;
            wire::write(pipe, &result).await
        }
        Err(error) => {
            wire::write(
                pipe,
                &Response::failure(
                    error
                        .downcast_ref::<FailureKind>()
                        .copied()
                        .unwrap_or(FailureKind::RequestFailed),
                ),
            )
            .await
        }
    }
}
