//! The parsing of an access token (IDN-3).

use std::sync::LazyLock;

use accipiter_identity::{JwtValidator, StaticKeySource};
use accipiter_ports::{AccessToken, IdentityRejection, TokenValidator, ValidatedIdentity};

use crate::check_code;
use crate::helpers::identity::{NOW, at, company_signer, validator};
use crate::signing::presented;

static VALIDATOR: LazyLock<JwtValidator<StaticKeySource>> = LazyLock::new(validator);

/// What the validator says of `input`; `None` when it can be no token.
fn validated(input: &[u8]) -> Option<Result<ValidatedIdentity, IdentityRejection>> {
    let sign = |message: &[u8]| company_signer().sign("EdDSA", message);
    let token = AccessToken::new(presented(input, sign)?);
    Some(VALIDATOR.validate(&token, None, at(NOW)))
}

/// Validates `input` as an access token of the invented issuers of the identity tests.
pub fn access_token(input: &[u8]) {
    if let Some(Err(rejection)) = validated(input) {
        check_code(rejection.code());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tst_2_13_the_run_starts_from_a_token_that_is_accepted() {
        let seed = include_bytes!("../corpus/access_token/valid");
        assert!(matches!(validated(seed), Some(Ok(_))));
    }
}
