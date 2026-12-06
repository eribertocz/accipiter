//! The request path, using only the interfaces of `ports`.
//!
//! In 0.2.0 the core holds the first stage of the request path: a [`RequestId`] from the
//! injected clock and randomness (REC-3.1), then authentication with the identity interface,
//! the brake on failed attempts (IDN-11.7) and the required scopes (IDN-6.6). Every identity
//! rejection and event goes to the [`EventSink`] (IDN-11.9). In development mode it also issues
//! the tokens of the test issuer (IDN-12.7). The program injects the real
//! components ([`Components`], ENG-2.2); a door calls only the core (ENG-2.3).
//!
//! The core re-exports the types of `ports` a door needs, so that a door depends only on the
//! core and the contracts.

#![forbid(unsafe_code)]

mod authentication;
mod brake;
mod query;

pub use accipiter_contracts::RequestId;
pub use accipiter_ports::{
    AccessToken, Clock, DevelopmentIssueFailed, DevelopmentRequestInvalid, DevelopmentToken,
    DevelopmentTokenIssuer, DevelopmentTokenRequest, DroppedScope, EventSink, Identity,
    IdentityRecord, IdentityRejection, IssuerId, Lane, MonotonicInstant, NameError, ProofContext,
    Randomness, RandomnessError, RequestIdError, Scope, ScopeInsufficient, SecurityEvent,
    SeededRandomness, Subject, SystemClock, SystemRandomness, TestClock, TokenScheme,
    TokenValidator, UserType, UtcTimestamp, ValidatedIdentity,
};
pub use authentication::{
    AuthenticationFailure, Components, DevelopmentTokenFailure, PresentedToken, RequestPath,
};
pub use query::{DataComponents, QueryPath, Received, ResultItem, ResultStream};
