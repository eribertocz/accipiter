//! The JWS signature, verified with `aws-lc-rs` (IDN-3.6, TEC-4.1).

use accipiter_ports::IdentityRejection;
use aws_lc_rs::signature::{
    self, ECDSA_P256_SHA256_FIXED, ED25519, RSA_PKCS1_2048_8192_SHA256, RSA_PSS_2048_8192_SHA256,
    RsaPublicKeyComponents, UnparsedPublicKey,
};

use crate::algorithm::Algorithm;
use crate::keys::{KeyMaterial, PublicJwk};

/// Verifies `signature` over `message` with `key` and `algorithm`.
///
/// The key type MUST correspond to the algorithm, and a key that declares its `alg` is used only
/// with that algorithm (RFC 7517, section 4.4).
///
/// # Errors
///
/// [`IdentityRejection::SignatureInvalid`] for a wrong signature, a key of another type or
/// algorithm, or any failure of the library (IDN-1.3).
pub(crate) fn verify(
    algorithm: Algorithm,
    key: &PublicJwk,
    message: &[u8],
    signature: &[u8],
) -> Result<(), IdentityRejection> {
    if key
        .declared_algorithm
        .as_deref()
        .is_some_and(|declared| declared != algorithm.name())
    {
        return Err(IdentityRejection::SignatureInvalid);
    }
    verify_material(algorithm, &key.material, message, signature)
}

/// Verifies `signature` over `message` with the public material `material` and `algorithm`.
///
/// # Errors
///
/// [`IdentityRejection::SignatureInvalid`] for a wrong signature, a key of another type, or any
/// failure of the library (IDN-1.3).
pub(crate) fn verify_material(
    algorithm: Algorithm,
    material: &KeyMaterial,
    message: &[u8],
    signature: &[u8],
) -> Result<(), IdentityRejection> {
    let verified = match (algorithm, material) {
        (Algorithm::Rs256, KeyMaterial::Rsa { modulus, exponent }) => rsa(
            &RSA_PKCS1_2048_8192_SHA256,
            modulus,
            exponent,
            message,
            signature,
        ),
        (Algorithm::Ps256, KeyMaterial::Rsa { modulus, exponent }) => rsa(
            &RSA_PSS_2048_8192_SHA256,
            modulus,
            exponent,
            message,
            signature,
        ),
        (Algorithm::Es256, KeyMaterial::P256 { point }) => {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
                .verify(message, signature)
                .is_ok()
        }
        (Algorithm::EdDsa, KeyMaterial::Ed25519 { public_key }) => {
            UnparsedPublicKey::new(&ED25519, public_key)
                .verify(message, signature)
                .is_ok()
        }
        _ => false,
    };
    if verified {
        Ok(())
    } else {
        Err(IdentityRejection::SignatureInvalid)
    }
}

fn rsa(
    parameters: &'static signature::RsaParameters,
    modulus: &[u8],
    exponent: &[u8],
    message: &[u8],
    signature: &[u8],
) -> bool {
    let components = RsaPublicKeyComponents {
        n: modulus,
        e: exponent,
    };
    components.verify(parameters, message, signature).is_ok()
}
