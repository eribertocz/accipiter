//! The checks of a token as the permission simulator names them (IDN-13.4).

use accipiter_ports::IdentityRejection;

/// One check of a token, in the order of IDN-13.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// IDN-3.1.
    Size,
    /// IDN-3.2.
    Format,
    /// IDN-3.3.
    Issuer,
    /// IDN-3.4.
    Algorithm,
    /// IDN-3.5 and the keys of the issuer (IDN-4.2).
    Key,
    /// IDN-3.6.
    Signature,
    /// IDN-3.7.
    Audience,
    /// IDN-3.8.
    Validity,
    /// IDN-3.9.
    Lifetime,
    /// IDN-3.10.
    Subject,
    /// IDN-3.11.
    Type,
    /// IDN-8.3.
    Machine,
    /// IDN-10.
    Sender,
}

impl Check {
    /// Every check, in the order of IDN-13.4.
    pub const ALL: [Self; 13] = [
        Self::Size,
        Self::Format,
        Self::Issuer,
        Self::Algorithm,
        Self::Key,
        Self::Signature,
        Self::Audience,
        Self::Validity,
        Self::Lifetime,
        Self::Subject,
        Self::Type,
        Self::Machine,
        Self::Sender,
    ];

    /// The name of the check in the output of the simulator.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Format => "format",
            Self::Issuer => "issuer",
            Self::Algorithm => "algorithm",
            Self::Key => "key",
            Self::Signature => "signature",
            Self::Audience => "audience",
            Self::Validity => "validity",
            Self::Lifetime => "lifetime",
            Self::Subject => "subject",
            Self::Type => "type",
            Self::Machine => "machine",
            Self::Sender => "sender",
        }
    }

    /// The check that `rejection` fails. Keys unavailable fail `key` and a token not yet valid
    /// fails `validity` (IDN-13.4); the `DPoP` scheme without `DPoP`, which the simulator never
    /// presents, fails `format`. The simulator validates without introspection (IDN-9), so a
    /// token inactive or an introspection unavailable never reaches it; both are named `sender`,
    /// the last check before introspection runs.
    #[must_use]
    pub const fn of(rejection: IdentityRejection) -> Self {
        match rejection {
            IdentityRejection::TokenTooLarge => Self::Size,
            IdentityRejection::TokenMalformed | IdentityRejection::TokenMissing => Self::Format,
            IdentityRejection::IssuerUnknown => Self::Issuer,
            IdentityRejection::AlgorithmNotAllowed => Self::Algorithm,
            IdentityRejection::KeyUnknown | IdentityRejection::KeysUnavailable => Self::Key,
            IdentityRejection::SignatureInvalid => Self::Signature,
            IdentityRejection::AudienceMismatch => Self::Audience,
            IdentityRejection::TokenExpired | IdentityRejection::TokenNotYetValid => Self::Validity,
            IdentityRejection::TokenLifetimeTooLong => Self::Lifetime,
            IdentityRejection::SubjectInvalid => Self::Subject,
            IdentityRejection::TokenType => Self::Type,
            IdentityRejection::MachineNotAllowed => Self::Machine,
            IdentityRejection::SenderProofInvalid
            | IdentityRejection::TokenInactive
            | IdentityRejection::IntrospectionUnavailable => Self::Sender,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_13_4_checks_are_named_in_their_order() {
        let names: Vec<&str> = Check::ALL.into_iter().map(Check::name).collect();
        assert_eq!(
            names,
            [
                "size",
                "format",
                "issuer",
                "algorithm",
                "key",
                "signature",
                "audience",
                "validity",
                "lifetime",
                "subject",
                "type",
                "machine",
                "sender"
            ]
        );
        assert!(Check::ALL.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(Check::of(IdentityRejection::KeysUnavailable), Check::Key);
        assert_eq!(
            Check::of(IdentityRejection::TokenNotYetValid),
            Check::Validity
        );
        assert_eq!(
            Check::of(IdentityRejection::SenderProofInvalid),
            Check::Sender
        );
    }
}
