use crate::protocol::Hello;
use crate::protocol::REMEMBERED_GRANTS_CAPABILITY;
use crate::protocol::RememberedGrantListHeader;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::wire;
use std::sync::Arc;
use tokio::net::windows::named_pipe::NamedPipeServer;

pub(super) async fn execute(
    pipe: &mut NamedPipeServer,
    engine: &Arc<super::engine::Engine>,
    peer: &Hello,
    request: &Request,
) -> eyre::Result<()> {
    eyre::ensure!(
        peer.capabilities
            .iter()
            .any(|cap| cap == REMEMBERED_GRANTS_CAPABILITY),
        "remembered grants capability required"
    );
    match request.operation.as_str() {
        "grants-list" => {
            let list = engine.list_remembered_grants().await?;
            let count = u32::try_from(list.grants.len())?;
            wire::write(pipe, &Response::code("grants-list")).await?;
            wire::write(pipe, &RememberedGrantListHeader { count }).await?;
            for summary in &list.grants {
                wire::write(pipe, summary).await?;
            }
            Ok(())
        }
        "grants-show" => {
            let id = request
                .lease_id
                .clone()
                .ok_or_else(|| eyre::eyre!("missing grant ID"))?;
            match engine.show_remembered_grant(id).await? {
                Some(detail) => {
                    wire::write(pipe, &Response::code("grants-show")).await?;
                    wire::write(pipe, &detail).await
                }
                None => wire::write(pipe, &Response::code("not_found")).await,
            }
        }
        "grants-revoke" => {
            let result = engine
                .revoke_remembered_grants(request.lease_id.clone())
                .await?;
            wire::write(pipe, &Response::code("grants-revoke")).await?;
            wire::write(pipe, &result).await
        }
        _ => wire::write(pipe, &Response::code("unsupported")).await,
    }
}
