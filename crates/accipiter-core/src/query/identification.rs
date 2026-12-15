//! Stage 2 of a data request, and the record of every rejection with its exact code
//! (REC-11.1, IDN-11.8, AUD-2.2).

use std::borrow::Cow;
use std::net::IpAddr;

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{AuditEvent, Identity, Scope, ScopeInsufficient, Status};

use super::{QueryPath, Received, Stage, records};
use crate::{AuthenticationFailure, PresentedToken};

impl QueryPath {
    /// Authenticates the caller of `received` (stage 2). A rejection is recorded in the audit
    /// log as the one end record of the request, with its exact code and without the token
    /// (IDN-11.8, AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`AuthenticationFailure`] with what the client may see (IDN-11.4).
    pub async fn identify(
        &self,
        received: &Received,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        let stage = self.time(received, Stage::Identify);
        let authenticated = self
            .identity
            .authenticate_exactly(&received.request_id, origin, presented)
            .await;
        drop(stage);
        match authenticated {
            Ok(identity) => Ok(identity),
            Err(refused) => {
                self.record_rejection(received, None, Cow::Borrowed(refused.code))
                    .await;
                Err(refused.failure)
            }
        }
    }

    /// Checks the scopes the route requires, at the end of stage 2 (REC-4.2, IDN-6.6). A
    /// rejection is recorded like any other (REC-11.1).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first missing scope.
    pub async fn require_scopes(
        &self,
        received: &Received,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        let stage = self.time(received, Stage::Identify);
        let checked = self
            .identity
            .require_scopes(&received.request_id, identity, scopes);
        drop(stage);
        if let Err(refused) = checked {
            self.record_rejection(received, Some(identity), Cow::Borrowed(refused.code()))
                .await;
        }
        checked
    }

    /// Records the rejection of `received` with the error `document`, for a check the door
    /// makes itself, such as stage 1 (REC-11.1).
    pub async fn record_rejected(
        &self,
        received: &Received,
        identity: Option<&Identity>,
        document: &ErrorDocument,
    ) {
        let event = records::rejection(
            received,
            records::context(received, identity),
            records::error_status(document),
            Vec::new(),
        );
        self.record_quietly(&event).await;
    }

    async fn record_rejection(
        &self,
        received: &Received,
        identity: Option<&Identity>,
        code: Cow<'static, str>,
    ) {
        let event = records::rejection(
            received,
            records::context(received, identity),
            Status::Error { code },
            Vec::new(),
        );
        self.record_quietly(&event).await;
    }

    /// Records `event` for a request that already fails: if the audit log does not confirm it,
    /// the request fails all the same, and no data leaves (AUD-1.1).
    pub(super) async fn record_quietly(&self, event: &AuditEvent) {
        let _ = self.components.audit.record(event).await;
    }
}
