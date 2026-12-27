//! The validation of a token for the permission simulator, which accepts the identifier of either
//! door (IDN-13.4, MCP-2.4b).

use accipiter_contracts::common::Door;
use accipiter_ports::{
    AccessToken, IdentityRejection, TokenValidator, UtcTimestamp, ValidatedIdentity,
};

use super::{JwtValidator, compact};
use crate::introspection::Introspection;
use crate::keys::KeySource;

/// What a token is worth, and at which door.
#[derive(Debug)]
pub struct Explained {
    /// The identity, or the first check that failed.
    pub result: Result<ValidatedIdentity, IdentityRejection>,
    /// The door whose checks ran, when the doors have different identifiers for the issuer of
    /// the token; its audience check passed unless `result` says otherwise.
    pub door: Option<Door>,
}

impl<S: KeySource, I: Introspection> JwtValidator<S, I> {
    /// Validates `token` at `now` as the API door does and, when only its audience fails, as the
    /// MCP door does (MCP-2.4b). It presents no `DPoP` proof (IDN-10.4).
    pub fn explain(&self, token: &AccessToken, now: UtcTimestamp) -> Explained {
        let api = self.validate(token, None, now);
        if !self.distinguishes_doors(token) {
            return Explained {
                result: api,
                door: None,
            };
        }
        if matches!(api, Err(IdentityRejection::AudienceMismatch)) {
            let mcp = self.validate_blocking(Door::Mcp, token, None, now);
            return Explained {
                result: mcp,
                door: Some(Door::Mcp),
            };
        }
        Explained {
            result: api,
            door: Some(Door::Api),
        }
    }

    /// Whether the issuer that `token` names, not trusted yet, has a different audience at each
    /// door.
    fn distinguishes_doors(&self, token: &AccessToken) -> bool {
        compact::parse(token.expose())
            .and_then(|parsed| self.issuer(&parsed.claims).cloned())
            .is_ok_and(|issuer| issuer.distinguishes_doors())
    }
}
