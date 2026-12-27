//! The first stage of the request path: the request identifier, then authentication
//! (IDN-1.2, IDN-11.7, IDN-11.9).

use std::net::IpAddr;
use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::{ErrorCode, IdentityCause};
use accipiter_contracts::common::Door;
use accipiter_ports::{
    AccessToken, Clock, DevelopmentRequestInvalid, DevelopmentToken, DevelopmentTokenIssuer,
    DevelopmentTokenRequest, DroppedScope, EventSink, Identity, IdentityRecord, IdentityRejection,
    IssuerId, ProofContext, Randomness, RequestIdError, Scope, ScopeInsufficient, SecurityEvent,
    TokenValidator, generate_request_id,
};

use crate::brake::FailureBrake;

/// The real components the program injects into the core (ENG-2.2).
pub struct Components {
    /// The clock (ENG-4.2).
    pub clock: Arc<dyn Clock>,
    /// The randomness (ENG-4.2).
    pub randomness: Arc<dyn Randomness>,
    /// The identity component (IDN-5).
    pub validator: Arc<dyn TokenValidator>,
    /// Where identity rejections and events go (IDN-11.9).
    pub events: Arc<dyn EventSink>,
    /// The test issuer, only in development mode (IDN-12.2).
    pub development: Option<Arc<dyn DevelopmentTokenIssuer>>,
}

/// What a request presented as its access token, as the door read it.
#[derive(Debug)]
pub enum PresentedToken {
    /// No `Authorization` header with the `Bearer` or `DPoP` scheme.
    Absent,
    /// An `Authorization` header that cannot be read as one token: repeated, or not text.
    Unreadable,
    /// A token outside the `Authorization` header: query string, body or cookie (IDN-1.5).
    Misplaced,
    /// The token of the `Authorization` header (IDN-1.5).
    Header {
        /// The token.
        token: AccessToken,
        /// What the request presents for `DPoP`: the scheme, the `DPoP` headers, the method and
        /// the URI (IDN-10.3). Only the API door gives it; `None` at a door without `DPoP`, where
        /// a DPoP-bound token is rejected (IDN-10.4).
        proof: Option<ProofContext>,
    },
}

/// Why a request was not authenticated, as the client sees it (IDN-11.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthenticationFailure {
    /// The origin is braked (IDN-11.7); the token was not validated.
    TooManyFailures {
        /// The seconds until the oldest counted failure leaves the window.
        retry_after_seconds: u64,
    },
    /// No token (IDN-11.3).
    TokenMissing,
    /// An invalid token, whatever check failed (IDN-11.4).
    TokenInvalid,
}

/// A request that authentication refused: what the client sees and the exact code, which only
/// the audit log receives (IDN-11.4, IDN-11.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    /// What the client sees.
    pub(crate) failure: AuthenticationFailure,
    /// The exact code.
    pub(crate) code: &'static str,
    /// Whether the origin of the request became braked by this rejection (IDN-11.7): the audit
    /// log then receives one `security` record (AUD-2.1).
    pub(crate) braked: bool,
}

impl Refused {
    const fn new(failure: AuthenticationFailure, code: &'static str) -> Self {
        Self {
            failure,
            code,
            braked: false,
        }
    }
}

/// A request that authentication accepted: the identity, and the scopes of its token dropped by
/// the ceiling of its issuer, which the audit log receives (IDN-6.3, AUD-2.1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Authenticated {
    /// The identity.
    pub(crate) identity: Identity,
    /// The dropped scopes, in the order of the token.
    pub(crate) dropped: Vec<DroppedScope>,
}

/// Why `POST /dev/token` issued no token (IDN-12.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevelopmentTokenFailure {
    /// The body is not a valid request: 400 `ACC_IDN_DEV_REQUEST_INVALID`.
    Invalid,
    /// The token could not be issued: `ACC_INTERNAL`.
    Internal,
}

/// The request path of the core: in 0.2.0, its first stage.
pub struct RequestPath {
    components: Components,
    brake: FailureBrake,
}

impl RequestPath {
    /// A request path with the components the program injects.
    #[must_use]
    pub fn new(components: Components) -> Self {
        Self {
            components,
            brake: FailureBrake::default(),
        }
    }

    /// The identifier of a new request, from the injected clock and randomness (REC-3.1).
    ///
    /// # Errors
    ///
    /// [`RequestIdError`] when the randomness fails or the clock is out of range.
    pub fn start(&self) -> Result<RequestId, RequestIdError> {
        generate_request_id(
            self.components.clock.as_ref(),
            self.components.randomness.as_ref(),
        )
    }

    /// Authenticates the request `request_id` of the API door from the network origin `origin`.
    ///
    /// The checks run in this order, and the first one that fails answers: the brake
    /// (IDN-11.7), the location of the token (IDN-1.5), then the token (IDN-3). Every rejection
    /// and every event of the identity goes to the event sink with its exact code (IDN-11.9);
    /// every invalid token counts for the brake.
    ///
    /// # Errors
    ///
    /// [`AuthenticationFailure`] with what the client may see.
    pub async fn authenticate(
        &self,
        request_id: &RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        self.authenticate_exactly(Door::Api, request_id, origin, presented)
            .await
            .map(|authenticated| authenticated.identity)
            .map_err(|refused| refused.failure)
    }

    /// [`RequestPath::authenticate`] at `door`, which decides the audience of the token (MCP-2.4b)
    /// while every door counts in the same brake (MCP-2.2b), with the exact code of a rejection and whether the origin
    /// became braked by it, and the scopes dropped by the ceiling, for the audit log (IDN-11.8,
    /// AUD-2.1).
    pub(crate) async fn authenticate_exactly(
        &self,
        door: Door,
        request_id: &RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Authenticated, Refused> {
        let now = self.components.clock.now_monotonic();
        if let Some(retry_after_seconds) = self.brake.retry_after_seconds(origin, now) {
            let code = ErrorCode::IdnTooManyFailures.text();
            self.record(code, None, request_id);
            return Err(Refused::new(
                AuthenticationFailure::TooManyFailures {
                    retry_after_seconds,
                },
                code,
            ));
        }
        let (token, proof) = match presented {
            PresentedToken::Absent => return Err(self.missing(request_id)),
            PresentedToken::Misplaced => {
                return Err(self.invalid(IdentityCause::TokenLocation.text(), origin, request_id));
            }
            PresentedToken::Unreadable => {
                return Err(self.invalid(IdentityCause::TokenMalformed.text(), origin, request_id));
            }
            PresentedToken::Header { token, proof } => (token, proof),
        };
        let instant = self.components.clock.now_utc();
        let validated = self
            .components
            .validator
            .validate_at(door, &token, proof.as_ref(), instant)
            .await;
        match validated {
            Ok(validated) => {
                let issuer = &validated.identity.issuer_id;
                let mut dropped = Vec::new();
                for event in &validated.events {
                    self.record(event.code(), Some(issuer), request_id);
                    let SecurityEvent::ScopeAboveCeiling(scope) = event;
                    dropped.push(*scope);
                }
                Ok(Authenticated {
                    identity: validated.identity,
                    dropped,
                })
            }
            Err(IdentityRejection::TokenMissing) => Err(self.missing(request_id)),
            Err(rejection) => Err(self.invalid(rejection.code(), origin, request_id)),
        }
    }

    /// Checks that `identity` has every scope of `scopes` (IDN-6.6, IDN-11.5).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first missing scope, recorded in the event sink.
    pub fn require_scopes(
        &self,
        request_id: &RequestId,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        for scope in scopes {
            if let Err(refused) = identity.require_scope(*scope) {
                self.record(refused.code(), Some(&identity.issuer_id), request_id);
                return Err(refused);
            }
        }
        Ok(())
    }

    /// Records an invalid token: the event sink receives `code`, and the brake counts it.
    fn invalid(&self, code: &'static str, origin: IpAddr, request_id: &RequestId) -> Refused {
        self.record(code, None, request_id);
        let now = self.components.clock.now_monotonic();
        let braked = self.brake.count_failure(origin, now);
        Refused {
            braked,
            ..Refused::new(AuthenticationFailure::TokenInvalid, code)
        }
    }

    /// Records a missing token (IDN-11.3).
    fn missing(&self, request_id: &RequestId) -> Refused {
        let code = ErrorCode::IdnTokenMissing.text();
        self.record(code, None, request_id);
        Refused::new(AuthenticationFailure::TokenMissing, code)
    }

    /// Whether the request path offers `POST /dev/token`: only in development mode (IDN-12.7).
    #[must_use]
    pub fn offers_development_tokens(&self) -> bool {
        self.components.development.is_some()
    }

    /// Issues a token of the test issuer for the body `body` of `POST /dev/token` (IDN-12.7).
    ///
    /// # Errors
    ///
    /// [`DevelopmentTokenFailure::Invalid`] for an invalid body, recorded in the event sink with
    /// the test issuer (IDN-11.9); [`DevelopmentTokenFailure::Internal`] outside development mode
    /// or when the token cannot be issued.
    pub fn issue_development_token(
        &self,
        request_id: &RequestId,
        body: &[u8],
    ) -> Result<DevelopmentToken, DevelopmentTokenFailure> {
        let issuer = self
            .components
            .development
            .as_ref()
            .ok_or(DevelopmentTokenFailure::Internal)?;
        let known = |request: &DevelopmentTokenRequest| {
            let resource = request.resource.as_deref();
            resource.is_none_or(|resource| issuer.knows_resource(resource))
        };
        let request = DevelopmentTokenRequest::from_json(body)
            .and_then(|request| {
                known(&request)
                    .then_some(request)
                    .ok_or(DevelopmentRequestInvalid)
            })
            .map_err(|invalid| {
                self.record(invalid.code(), Some(issuer.issuer_id()), request_id);
                DevelopmentTokenFailure::Invalid
            })?;
        let now = self.components.clock.now_utc();
        issuer
            .issue(&request, now, self.components.randomness.as_ref())
            .map_err(|_| DevelopmentTokenFailure::Internal)
    }

    fn record(&self, code: &'static str, issuer_id: Option<&IssuerId>, request_id: &RequestId) {
        self.components.events.record(&IdentityRecord {
            code,
            issuer_id: issuer_id.cloned(),
            request_id: *request_id,
        });
    }
}
