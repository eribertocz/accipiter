//! The JWS algorithms Accipiter verifies (IDN-3.4, TEC-4.1).

/// An asymmetric signature algorithm of JWS (RFC 7518, RFC 8037).
///
/// `none` and the symmetric algorithms have no variant, so they cannot be configured or accepted
/// (IDN-3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Algorithm {
    /// RSASSA-PKCS1-v1_5 with SHA-256.
    Rs256,
    /// RSASSA-PSS with SHA-256.
    Ps256,
    /// ECDSA with P-256 and SHA-256.
    Es256,
    /// Ed25519 (RFC 8037).
    EdDsa,
}

/// Why an algorithm name cannot be configured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlgorithmNameError {
    /// `none` or a symmetric algorithm, which are never allowed (IDN-3.4).
    Forbidden,
    /// A name that is not one of the supported algorithms.
    Unknown,
}

impl Algorithm {
    /// The allowed list when an issuer declares none (IDN-3.4).
    pub const DEFAULT: [Self; 4] = [Self::Rs256, Self::Ps256, Self::Es256, Self::EdDsa];

    /// Returns the algorithm of the JWS name `name`, compared exactly.
    ///
    /// # Errors
    ///
    /// [`AlgorithmNameError`] for `none`, `HS256`, `HS384`, `HS512` or any other name.
    pub fn from_name(name: &str) -> Result<Self, AlgorithmNameError> {
        match name {
            "RS256" => Ok(Self::Rs256),
            "PS256" => Ok(Self::Ps256),
            "ES256" => Ok(Self::Es256),
            "EdDSA" => Ok(Self::EdDsa),
            "none" | "HS256" | "HS384" | "HS512" => Err(AlgorithmNameError::Forbidden),
            _ => Err(AlgorithmNameError::Unknown),
        }
    }

    /// Returns the JWS name of the algorithm.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rs256 => "RS256",
            Self::Ps256 => "PS256",
            Self::Es256 => "ES256",
            Self::EdDsa => "EdDSA",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_3_4_none_and_symmetric_algorithms_are_forbidden() {
        for name in ["none", "HS256", "HS384", "HS512"] {
            assert_eq!(
                Algorithm::from_name(name),
                Err(AlgorithmNameError::Forbidden)
            );
        }
        for name in ["rs256", "RS512", "ES384", ""] {
            assert_eq!(Algorithm::from_name(name), Err(AlgorithmNameError::Unknown));
        }
        for algorithm in Algorithm::DEFAULT {
            assert_eq!(Algorithm::from_name(algorithm.name()), Ok(algorithm));
        }
    }
}
