use super::Client;
use crate::protocol::MAX_REMEMBERED_GRANTS;
use crate::protocol::REMEMBERED_GRANTS_CAPABILITY;
use crate::protocol::RememberedGrantDetail;
use crate::protocol::RememberedGrantList;
use crate::protocol::RememberedGrantListHeader;
use crate::protocol::RememberedGrantRevokeResult;
use crate::protocol::RememberedGrantSummary;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::wire;
use tokio::time::timeout;

impl Client {
    /// List active remembered consent grants without exposing any secret bytes.
    ///
    /// Does not autostart the broker.
    ///
    /// # Errors
    /// Returns an error if the broker is unavailable, incompatible, or returns malformed frames.
    pub async fn list_remembered_grants(&self) -> eyre::Result<RememberedGrantList> {
        let request = Request::control("grants-list", None);
        request.validate()?;
        timeout(self.request_timeout, async {
            let mut pipe = self
                .connect(false, Some(REMEMBERED_GRANTS_CAPABILITY))
                .await?;
            wire::write(&mut pipe, &request).await?;
            let reply: Response = wire::read(&mut pipe).await?;
            eyre::ensure!(
                reply.code == "grants-list",
                "remembered grants list rejected"
            );
            let header: RememberedGrantListHeader = wire::read(&mut pipe).await?;
            let count = usize::try_from(header.count)
                .map_err(|_overflow| eyre::eyre!("invalid grant count"))?;
            eyre::ensure!(count <= MAX_REMEMBERED_GRANTS, "grant list exceeds limit");
            let mut grants = Vec::with_capacity(count);
            for _ in 0..count {
                let summary: RememberedGrantSummary = wire::read(&mut pipe).await?;
                grants.push(summary);
            }
            Ok(RememberedGrantList { grants })
        })
        .await
        .map_err(|_redacted_error| eyre::eyre!("broker control timeout"))?
    }

    /// Look up full non-secret metadata for one active remembered consent grant by UUID.
    ///
    /// Does not autostart the broker.
    ///
    /// # Errors
    /// Returns an error if the ID is invalid, not found, or the broker rejects or times out the request.
    pub async fn show_remembered_grant(&self, id: String) -> eyre::Result<RememberedGrantDetail> {
        let request = Request::control("grants-show", Some(id));
        request.validate()?;
        timeout(self.request_timeout, async {
            let mut pipe = self
                .connect(false, Some(REMEMBERED_GRANTS_CAPABILITY))
                .await?;
            wire::write(&mut pipe, &request).await?;
            let reply: Response = wire::read(&mut pipe).await?;
            if reply.code == "not_found" {
                eyre::bail!("remembered grant not found");
            }
            eyre::ensure!(
                reply.code == "grants-show",
                "remembered grant lookup rejected"
            );
            wire::read(&mut pipe).await
        })
        .await
        .map_err(|_redacted_error| eyre::eyre!("broker control timeout"))?
    }

    /// Revoke one remembered grant by UUID, or all remembered grants when `id` is `None`.
    ///
    /// Does not autostart the broker.
    ///
    /// # Errors
    /// Returns an error if the ID is invalid or the broker rejects or times out the request.
    pub async fn revoke_remembered_grants(
        &self,
        id: Option<String>,
    ) -> eyre::Result<RememberedGrantRevokeResult> {
        let request = Request::control("grants-revoke", id);
        request.validate()?;
        timeout(self.request_timeout, async {
            let mut pipe = self
                .connect(false, Some(REMEMBERED_GRANTS_CAPABILITY))
                .await?;
            wire::write(&mut pipe, &request).await?;
            let reply: Response = wire::read(&mut pipe).await?;
            eyre::ensure!(
                reply.code == "grants-revoke",
                "remembered grants revocation rejected"
            );
            wire::read(&mut pipe).await
        })
        .await
        .map_err(|_redacted_error| eyre::eyre!("broker control timeout"))?
    }
}
