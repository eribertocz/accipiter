//! Stage 2 of a data request, and the record of every rejection with its exact code
//! (REC-11.1, IDN-11.8, AUD-2.2): a rejection by the brake is counted in the record of its
//! origin and minute instead (AUD-2.3). The origin that becomes braked and the scopes dropped by
//! the ceiling are `security` records (AUD-2.1).

use std::borrow::Cow;
use std::net::IpAddr;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditEvent, GroupedRejection, Identity, RejectionOrigin, RequestContext, Scope,
    ScopeInsufficient, SecurityRecord, Status,
};

use super::{QueryPath, Received, Stage, records};
use crate::authentication::{Authenticated, Refused};
use crate::{AuthenticationFailure, PresentedToken};

/// The codes of the rejections grouped per origin and minute (AUD-2.3).
const GROUPED: [ErrorCode; 2] = [ErrorCode::IdnTooManyFailures, ErrorCode::LimRate];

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
        self.identify_recorded(received, origin, presented, |status| {
            let context = records::context(received, None);
            records::rejection(received, context, status, Vec::new())
        })
        .await
    }

    /// Stage 2 of a request to any function whose rejection is one `request` end record, which
    /// `record` writes from its status (AUD-2.2); a rejection by the brake is counted in the
    /// record of its origin and minute instead (AUD-2.3).
    pub(super) async fn identify_recorded(
        &self,
        received: &Received,
        origin: IpAddr,
        presented: PresentedToken,
        record: impl FnOnce(Status) -> AuditEvent,
    ) -> Result<Identity, AuthenticationFailure> {
        let _ = received.origin.set(origin);
        let stage = self.time(received, Stage::Identify);
        let authenticated = self
            .identity
            .authenticate_exactly(received.door, &received.request_id, origin, presented)
            .await;
        drop(stage);
        match authenticated {
            Ok(authenticated) => Ok(self.accepted(authenticated).await),
            Err(refused) => {
                let context = records::context(received, None);
                if !self.grouped(origin, &refused, &context).await {
                    let code = Cow::Borrowed(refused.code);
                    self.record_quietly(&record(Status::Error { code })).await;
                }
                Err(refused.failure)
            }
        }
    }

    /// The identity of an accepted request, once the scopes its token lost to the ceiling of its
    /// issuer are recorded as one `security` record (AUD-2.1).
    pub(super) async fn accepted(&self, authenticated: Authenticated) -> Identity {
        let Authenticated { identity, dropped } = authenticated;
        if !dropped.is_empty() {
            let event = AuditEvent::Security(SecurityRecord::ScopeAboveCeiling {
                issuer_id: identity.issuer_id.clone(),
                scopes_dropped: dropped,
            });
            self.record_quietly(&event).await;
        }
        identity
    }

    /// Handles a rejection by authentication of a request from `origin` with `context`: when the
    /// origin became braked by it, one `security` record (AUD-2.1); when it is a rejection by the
    /// brake, its count in the record of its origin and minute (AUD-2.3). Answers whether it was
    /// counted there, and so has no record of its own.
    pub(super) async fn grouped(
        &self,
        origin: IpAddr,
        refused: &Refused,
        context: &RequestContext,
    ) -> bool {
        self.record_braked(origin, refused).await;
        self.count_if_grouped(origin, refused.code, context).await
    }

    /// One `security` record when the origin of `refused` became braked by it (AUD-2.1).
    pub(super) async fn record_braked(&self, origin: IpAddr, refused: &Refused) {
        if refused.braked {
            let event = AuditEvent::Security(SecurityRecord::Brake {
                origin: RejectionOrigin::of(origin),
            });
            self.record_quietly(&event).await;
        }
    }

    /// Counts a rejection with `code` of a request from `origin` in the record of its origin and
    /// minute when `code` is grouped (AUD-2.3), and answers whether it was.
    pub(super) async fn count_if_grouped(
        &self,
        origin: IpAddr,
        code: &str,
        context: &RequestContext,
    ) -> bool {
        let Some(code) = GROUPED.iter().find(|grouped| grouped.text() == code) else {
            return false;
        };
        let rejection = GroupedRejection {
            context: context.clone(),
            origin: RejectionOrigin::of(origin),
            code: code.text(),
        };
        self.components.audit.count_rejection(&rejection).await;
        true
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
            let code = Cow::Borrowed(refused.code());
            let context = records::context(received, Some(identity));
            let event = records::rejection(received, context, Status::Error { code }, Vec::new());
            self.record_quietly(&event).await;
        }
        checked
    }

    /// Checks that `identity` holds one of `scopes`, which all pass when there are none, for a
    /// function whose rejection is one `request` end record, which `record` writes from its
    /// status (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first of `scopes`.
    pub(super) async fn require_one_scope(
        &self,
        received: &Received,
        identity: &Identity,
        scopes: &[Scope],
        record: impl FnOnce(Status) -> AuditEvent,
    ) -> Result<(), ScopeInsufficient> {
        let stage = self.time(received, Stage::Identify);
        let holds = |scope: &Scope| identity.require_scope(*scope).is_ok();
        if scopes.iter().any(holds) {
            return Ok(());
        }
        let first = scopes.get(..1).unwrap_or_default();
        let checked = self
            .identity
            .require_scopes(&received.request_id, identity, first);
        drop(stage);
        if let Err(refused) = checked {
            let code = Cow::Borrowed(refused.code());
            self.record_quietly(&record(Status::Error { code })).await;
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

    /// Records the rejection of `received` with the code `code`, for a check whose answer has no
    /// error document of its own, such as an error of the protocol of the door (AUD-2.2,
    /// MCP-2.2b).
    pub async fn record_refused(
        &self,
        received: &Received,
        identity: &Identity,
        code: &'static str,
    ) {
        let context = records::context(received, Some(identity));
        let code = Cow::Borrowed(code);
        let event = records::rejection(received, context, Status::Error { code }, Vec::new());
        self.record_quietly(&event).await;
    }

    /// Whether the refusal with the error `document` of the request `received`, with `context`, was
    /// counted in the record of its origin and minute (AUD-2.3), and so has no record of its own.
    pub(super) async fn refusal_grouped(
        &self,
        received: &Received,
        document: &ErrorDocument,
        context: &RequestContext,
    ) -> bool {
        match received.origin.get() {
            Some(origin) => {
                self.count_if_grouped(*origin, document.code.as_str(), context)
                    .await
            }
            None => false,
        }
    }

    /// Records `event` for a request that already fails: if the audit log does not confirm it,
    /// the request fails all the same, and no data leaves (AUD-1.1).
    pub(super) async fn record_quietly(&self, event: &AuditEvent) {
        let _ = self.components.audit.record(event).await;
    }
}
