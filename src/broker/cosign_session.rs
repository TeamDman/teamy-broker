use super::phone::Controller;
use super::phone::CosignOutcome;
use crate::protocol::FailureKind;
use crate::protocol::Hello;
use crate::protocol::PHONE_COSIGN_CAPABILITY;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::SignedUpdateManifest;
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
    request: &Request,
) -> eyre::Result<()> {
    let controller = resolve_controller(engine)?;
    execute_with(pipe, engine, peer, request, &controller).await
}

fn resolve_controller(engine: &Arc<super::engine::Engine>) -> eyre::Result<Arc<Controller>> {
    #[cfg(test)]
    if let Some(controller) = engine
        .fixture_controller
        .lock()
        .map_err(|_redacted| eyre::eyre!("phone controller unavailable"))?
        .clone()
    {
        return Ok(controller);
    }
    #[cfg(not(test))]
    let _ = engine;
    Controller::resident()
}

pub(crate) async fn execute_with(
    pipe: &mut NamedPipeServer,
    engine: &Arc<super::engine::Engine>,
    peer: &Hello,
    request: &Request,
    controller: &Controller,
) -> eyre::Result<()> {
    eyre::ensure!(
        peer.capabilities
            .iter()
            .any(|cap| cap == PHONE_COSIGN_CAPABILITY),
        "phone co-sign capability required"
    );

    match request.operation.as_str() {
        "phone-cosigner-export" => match controller.cosigner_info() {
            Ok(info) => {
                wire::write(pipe, &Response::code("phone-cosigner")).await?;
                wire::write(pipe, &info).await
            }
            Err(_redacted) => {
                wire::write(pipe, &Response::failure(FailureKind::RequestFailed)).await
            }
        },
        "phone-cosign-manifest" => {
            let manifest: SignedUpdateManifest =
                time::timeout(Duration::from_secs(5), wire::read(pipe)).await??;
            if manifest.validate().is_err() {
                return wire::write(pipe, &Response::failure(FailureKind::RequestFailed)).await;
            }
            let Ok(_work) = engine.control_work() else {
                return wire::write(pipe, &Response::failure(FailureKind::ApprovalUnavailable))
                    .await;
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let _guard = super::cancel_guard::CancelGuard(Arc::clone(&cancel));
            let Ok(pending) = controller.begin_cosign(manifest, cancel) else {
                return wire::write(pipe, &Response::failure(FailureKind::ApprovalUnavailable))
                    .await;
            };
            // Client EOF drops CancelGuard and cancels the pending phone request immediately.
            let outcome = tokio::select! {
                outcome = pending.wait() => outcome,
                _ = pipe.read_u8() => return Ok(()),
            };
            match outcome {
                CosignOutcome::Approved(result) => {
                    wire::write(pipe, &Response::code("phone-cosigned")).await?;
                    wire::write(pipe, &result).await
                }
                CosignOutcome::Denied => {
                    wire::write(pipe, &Response::failure(FailureKind::UserDenied)).await
                }
                CosignOutcome::TimedOut => {
                    wire::write(pipe, &Response::failure(FailureKind::ApprovalTimedOut)).await
                }
                CosignOutcome::Cancelled => {
                    wire::write(pipe, &Response::failure(FailureKind::RequestCancelled)).await
                }
            }
        }
        _ => wire::write(pipe, &Response::code("unsupported")).await,
    }
}
