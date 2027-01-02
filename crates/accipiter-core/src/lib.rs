//! The request path, using only the interfaces of `ports`.
//!
//! In 0.2.0 the core holds the first stage of the request path: a [`RequestId`] from the
//! injected clock and randomness (REC-3.1), then authentication with the identity interface,
//! the brake on failed attempts (IDN-11.7) and the required scopes (IDN-6.6). Every identity
//! rejection and event goes to the [`EventSink`] (IDN-11.9). In development mode it also issues
//! the tokens of the test issuer (IDN-12.7). The program injects the real
//! components ([`Components`], ENG-2.2); a door calls only the core (ENG-2.3).
//!
//! In 0.3.0 it also holds the data request path ([`QueryPath`]): stages 3 to 10, the stream of
//! the result, and the receipts kept for the `arrow` format (API-4.2); and the status and the
//! cancellation of a request from any replica (API-6); and the administration of the model
//! registry, recorded before it is applied (ADM-1.2, ADM-3); the readiness of the replica,
//! from a background check of its dependencies (API-9.2); and the document of the receipt keys
//! (RCP-4.3). In 0.6.0 it also verifies receipts (RCP-6.2a), regenerates the auditor and operator
//! levels of a receipt (RCP-5.2, RCP-6.4a, RCP-6.5a) and compares two requests (RCP-6.7a). For
//! 0.7.0 it holds the path every discover function that executes no query takes (DIS-1.7a).
//!
//! The core re-exports the types of `ports` a door needs, so that a door depends only on the
//! core and the contracts; [`interfaces`] re-exports what wiring the data request path takes,
//! for the program and for the test implementations of a door.
//!
//! The program injects the components; a door then asks for the identifier of each request and
//! authenticates it before anything else (REC-3.1, IDN-1.2):
//!
//! ```
//! use std::future::Future;
//! use std::net::{IpAddr, Ipv4Addr};
//! use std::sync::Arc;
//! use std::task::{Context, Poll, Waker};
//!
//! use accipiter_core::{
//!     AccessToken, AuthenticationFailure, Components, EventSink, IdentityRecord, IdentityRejection,
//!     PresentedToken, ProofContext, RequestPath, SeededRandomness, TestClock, TokenValidator,
//!     UtcTimestamp, ValidatedIdentity,
//! };
//!
//! /// A validator that accepts no token.
//! struct NoTokens;
//!
//! impl TokenValidator for NoTokens {
//!     fn validate(
//!         &self,
//!         _token: &AccessToken,
//!         _proof: Option<&ProofContext>,
//!         _now: UtcTimestamp,
//!     ) -> Result<ValidatedIdentity, IdentityRejection> {
//!         Err(IdentityRejection::TokenMalformed)
//!     }
//! }
//!
//! /// A sink that keeps nothing.
//! struct Ignored;
//!
//! impl EventSink for Ignored {
//!     fn record(&self, _record: &IdentityRecord) {}
//! }
//!
//! let path = RequestPath::new(Components {
//!     clock: Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0))),
//!     randomness: Arc::new(SeededRandomness::new(7)),
//!     validator: Arc::new(NoTokens),
//!     events: Arc::new(Ignored),
//!     development: None,
//! });
//! let request_id = path.start().unwrap();
//! let origin = IpAddr::V4(Ipv4Addr::LOCALHOST);
//! let mut answer = std::pin::pin!(path.authenticate(&request_id, origin, PresentedToken::Absent));
//! let polled = answer.as_mut().poll(&mut Context::from_waker(Waker::noop()));
//! assert!(matches!(polled, Poll::Ready(Err(AuthenticationFailure::TokenMissing))));
//! ```

#![forbid(unsafe_code)]

mod authentication;
mod brake;
pub mod interfaces;
mod query;

pub use accipiter_contracts::RequestId;
pub use accipiter_ports::{
    AccessToken, Clock, DevelopmentIssueFailed, DevelopmentRequestInvalid, DevelopmentToken,
    DevelopmentTokenIssuer, DevelopmentTokenRequest, DroppedScope, EventSink, ExportFormat,
    Identity, IdentityRecord, IdentityRejection, IssuerId, Lane, MonotonicInstant, NameError,
    ProofContext, Randomness, RandomnessError, RequestIdError, Scope, ScopeInsufficient,
    SecurityEvent, SeededRandomness, Subject, SystemClock, SystemRandomness, TestClock,
    TokenScheme, TokenValidator, UserType, UtcTimestamp, ValidatedIdentity,
};
pub use accipiter_ports::{
    AuditRange, AuditReadError, Discrepancy, DiscrepancyKind, MinePage, OutcomeStatus, PageLimit,
    PageRequest, RecordedUser, SearchFilter, SearchPage, SearchRequest, TimestampEntry,
    TimestampReport, UsageCounts, UsageDays, UsageEntry, UtcDay, Verification, parse_instant,
};
pub use accipiter_ports::{CatalogPage, CatalogPageRequest, CatalogView, KnownVersions};
pub use accipiter_ports::{
    InvalidReceipt, KeySetFailure, RequestOutcome, RequestState, RequestStatus, VerifyFailure,
    VerifyNotice,
};
pub use authentication::{
    AuthenticationFailure, Components, DevelopmentTokenFailure, PresentedToken, RequestPath,
};
pub use query::{
    AdminAnswer, AdminReceived, AuditCaller, AuditReadAnswer, AuditReadRequest, BatchSettings,
    CachePurge, CacheState, CancelAnswer, CatalogAsked, CatalogOperation, CatalogReply,
    ClientLimits, Collected, Collecting, Comparison, DEFAULT_STATUS_RETENTION, DataComponents,
    DiscoverChecked, DiscoverComponents, DiscoverFunction, DiscoverPin, DiscoverReceived,
    DroppedRequest, ExportSettings, FirstPage, Freshness, JobCancellation, JobSettings, JobTimes,
    ModelOperation, OfferedFunctions, PageSet, PageSettings, QueryPath, READINESS_INTERVAL,
    ReadinessWatch, ReceiptVerdict, Received, Regeneration, ReplicaStatus, RequestKind,
    RequestPlace, ResultItem, ResultStream, SessionReceived, arrow_schema,
};
