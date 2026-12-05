//! Why a token was rejected, with the exact code of the registry (IDN-3).

use std::fmt;

/// The rejection of an access token, carrying its exact code.
///
/// The exact code goes to the audit log; the client receives only the class (IDN-11.4). No
/// variant carries any part of the token (IDN-1.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentityRejection {
    /// Larger than the maximum size (IDN-3.1).
    TokenTooLarge,
    /// Not a signed JWT in compact serialization, a `crit` header, or a claim of another JSON
    /// type than its rule gives (IDN-3.2).
    TokenMalformed,
    /// No declared issuer has this `iss` (IDN-3.3).
    IssuerUnknown,
    /// The algorithm is not allowed for the issuer (IDN-3.4).
    AlgorithmNotAllowed,
    /// No key of the issuer has this `kid` (IDN-3.5).
    KeyUnknown,
    /// The signature does not verify with the key (IDN-3.6).
    SignatureInvalid,
    /// The audience is missing or does not contain this service (IDN-3.7).
    AudienceMismatch,
    /// `exp` is missing or passed (IDN-3.8).
    TokenExpired,
    /// `nbf` or `iat` is in the future (IDN-3.8).
    TokenNotYetValid,
    /// The lifetime exceeds the maximum of the issuer (IDN-3.9).
    TokenLifetimeTooLong,
    /// `sub` is missing or not of 1 to 200 characters (IDN-3.10).
    SubjectInvalid,
    /// The `typ` header is not `at+jwt` where the issuer requires it (IDN-3.11).
    TokenType,
    /// The keys of the issuer are not available (IDN-4.2).
    KeysUnavailable,
    /// A token of a machine whose client is not declared in `machine_clients` (IDN-8.3).
    MachineNotAllowed,
    /// A DPoP-bound token without a valid proof, or a token without `cnf` where the issuer
    /// requires `DPoP` (IDN-10.1, IDN-10.3, IDN-10.4).
    SenderProofInvalid,
    /// The introspection endpoint answered that the token is not `active = true` (IDN-9.1).
    TokenInactive,
    /// The introspection endpoint gave no answer, or not a JSON object with a boolean `active`
    /// (IDN-9.3, IDN-9.5).
    IntrospectionUnavailable,
    /// The `DPoP` scheme for an issuer that does not declare `sender_constraint = "dpop"`: like
    /// any other scheme, it carries no token (IDN-1.5).
    TokenMissing,
}

impl IdentityRejection {
    /// The exact code of the registry.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::TokenTooLarge => "ACC_IDN_TOKEN_TOO_LARGE",
            Self::TokenMalformed => "ACC_IDN_TOKEN_MALFORMED",
            Self::IssuerUnknown => "ACC_IDN_ISSUER_UNKNOWN",
            Self::AlgorithmNotAllowed => "ACC_IDN_ALGORITHM_NOT_ALLOWED",
            Self::KeyUnknown => "ACC_IDN_KEY_UNKNOWN",
            Self::SignatureInvalid => "ACC_IDN_SIGNATURE_INVALID",
            Self::AudienceMismatch => "ACC_IDN_AUDIENCE_MISMATCH",
            Self::TokenExpired => "ACC_IDN_TOKEN_EXPIRED",
            Self::TokenNotYetValid => "ACC_IDN_TOKEN_NOT_YET_VALID",
            Self::TokenLifetimeTooLong => "ACC_IDN_TOKEN_LIFETIME_TOO_LONG",
            Self::SubjectInvalid => "ACC_IDN_SUBJECT_INVALID",
            Self::TokenType => "ACC_IDN_TOKEN_TYPE",
            Self::KeysUnavailable => "ACC_IDN_KEYS_UNAVAILABLE",
            Self::MachineNotAllowed => "ACC_IDN_MACHINE_NOT_ALLOWED",
            Self::SenderProofInvalid => "ACC_IDN_SENDER_PROOF_INVALID",
            Self::TokenInactive => "ACC_IDN_TOKEN_INACTIVE",
            Self::IntrospectionUnavailable => "ACC_IDN_INTROSPECTION_UNAVAILABLE",
            Self::TokenMissing => "ACC_IDN_TOKEN_MISSING",
        }
    }
}

impl fmt::Display for IdentityRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the access token was rejected ({})", self.code())
    }
}

impl std::error::Error for IdentityRejection {}

/// The identity lacks the scope a function requires (IDN-6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopeInsufficient {
    /// The scope the function requires.
    pub required: crate::Scope,
}

impl ScopeInsufficient {
    /// The code of the registry.
    #[must_use]
    pub const fn code(self) -> &'static str {
        "ACC_IDN_SCOPE_INSUFFICIENT"
    }
}

impl fmt::Display for ScopeInsufficient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the scope {} is required", self.required.name())
    }
}

impl std::error::Error for ScopeInsufficient {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_3_1_every_rejection_has_an_identity_code() {
        let rejections = [
            IdentityRejection::TokenTooLarge,
            IdentityRejection::TokenMalformed,
            IdentityRejection::IssuerUnknown,
            IdentityRejection::AlgorithmNotAllowed,
            IdentityRejection::KeyUnknown,
            IdentityRejection::SignatureInvalid,
            IdentityRejection::AudienceMismatch,
            IdentityRejection::TokenExpired,
            IdentityRejection::TokenNotYetValid,
            IdentityRejection::TokenLifetimeTooLong,
            IdentityRejection::SubjectInvalid,
            IdentityRejection::TokenType,
            IdentityRejection::KeysUnavailable,
            IdentityRejection::MachineNotAllowed,
            IdentityRejection::SenderProofInvalid,
            IdentityRejection::TokenInactive,
            IdentityRejection::IntrospectionUnavailable,
            IdentityRejection::TokenMissing,
        ];
        for rejection in rejections {
            assert_eq!(rejection.code().split('_').nth(1), Some("IDN"));
            assert!(rejection.to_string().contains(rejection.code()));
        }
    }
}
