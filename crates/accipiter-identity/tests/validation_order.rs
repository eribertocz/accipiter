//! The checks of IDN-3, in their order, against the attack catalog.

#![cfg(test)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_contracts::base64;
use accipiter_identity::JwtValidator;
use accipiter_ports::{AccessToken, IdentityRejection, TokenValidator};
use aws_lc_rs::hmac;
use common::*;
use serde_json::json;

fn counting(inner: Option<accipiter_identity::StaticKeySource>) -> JwtValidator<CountingKeys> {
    let keys = CountingKeys {
        inner,
        calls: AtomicUsize::new(0),
    };
    JwtValidator::new(settings(), keys)
}

#[test]
fn idn_3_1_a_token_larger_than_16_kib_is_rejected_before_parsing() {
    let validator = counting(Some(keys()));
    let large = AccessToken::new("a".repeat(16 * 1024 + 1));
    assert_eq!(
        validator.validate(&large, None, at(NOW)),
        Err(IdentityRejection::TokenTooLarge)
    );
    let padded = company_token(&claims_with(&json!({"padding": "x".repeat(16 * 1024)})));
    assert_eq!(rejection(&padded), IdentityRejection::TokenTooLarge);
    let limit = AccessToken::new("a".repeat(16 * 1024));
    assert_eq!(
        validator.validate(&limit, None, at(NOW)),
        Err(IdentityRejection::TokenMalformed)
    );
}

#[test]
fn idn_3_2_text_that_is_not_a_jwt_is_rejected() {
    let valid = company_token(&claims());
    let parts: Vec<&str> = valid.split('.').collect();
    let encrypted = format!(
        "{}.{}.{}.{}.{}",
        parts[0], parts[1], parts[2], parts[1], parts[2]
    );
    let not_object = format!("{}.{}.{}", parts[0], encode_part(&json!([1])), parts[2]);
    let padded = format!("{}=.{}.{}", parts[0], parts[1], parts[2]);
    for text in [
        "",
        "not a token",
        "a.b",
        &format!("{}.{}", parts[0], parts[1]),
        &encrypted,
        &not_object,
        &padded,
        &format!("{}.{}.%%", parts[0], parts[1]),
    ] {
        assert_eq!(rejection(text), IdentityRejection::TokenMalformed, "{text}");
    }
}

#[test]
fn idn_3_2_a_header_without_alg_or_with_crit_is_malformed() {
    let signer = company_signer();
    let no_alg = token(&signer, &json!({"kid": "ed-1"}), &claims());
    assert_eq!(rejection(&no_alg), IdentityRejection::TokenMalformed);
    let crit = token(
        &signer,
        &json!({"alg": "EdDSA", "kid": "ed-1", "crit": ["exp"]}),
        &claims(),
    );
    assert_eq!(rejection(&crit), IdentityRejection::TokenMalformed);
}

#[test]
fn idn_3_3_an_undeclared_issuer_is_rejected() {
    let token = company_token(&claims_with(
        &json!({"iss": "https://login.attacker.example"}),
    ));
    assert_eq!(rejection(&token), IdentityRejection::IssuerUnknown);
    let missing = company_token(&claims_with(&json!({"iss": null})));
    assert_eq!(rejection(&missing), IdentityRejection::IssuerUnknown);
}

#[test]
fn idn_2_1_only_declared_issuers_are_trusted() {
    let token = company_token(&claims_with(
        &json!({"iss": "https://login.test.example/realms/other"}),
    ));
    assert_eq!(rejection(&token), IdentityRejection::IssuerUnknown);
    assert!(validate(&company_token(&claims())).is_ok());
}

#[test]
fn idn_2_3_an_issuer_equal_except_for_a_trailing_slash_or_case_is_rejected() {
    for iss in [
        format!("{COMPANY}/"),
        COMPANY.to_uppercase(),
        COMPANY.replace(
            "https://login.test.example",
            "https://login.test.example:443",
        ),
        COMPANY.replace("internal", "intern%61l"),
    ] {
        let token = company_token(&claims_with(&json!({ "iss": iss })));
        assert_eq!(rejection(&token), IdentityRejection::IssuerUnknown, "{iss}");
    }
}

#[test]
fn idn_3_4_alg_none_is_rejected() {
    let input = format!(
        "{}.{}",
        encode_part(&json!({"alg": "none", "kid": "ed-1"})),
        encode_part(&claims())
    );
    assert_eq!(
        rejection(&format!("{input}.")),
        IdentityRejection::AlgorithmNotAllowed
    );
}

#[test]
fn idn_3_4_hs256_signed_with_the_public_key_as_secret_is_rejected() {
    let public = company_signer().jwk("ed-1");
    let secret = base64::decode_url(public["x"].as_str().unwrap()).unwrap();
    let input = format!(
        "{}.{}",
        encode_part(&header("HS256", "ed-1")),
        encode_part(&claims())
    );
    let tag = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, &secret),
        input.as_bytes(),
    );
    let token = format!("{input}.{}", base64::encode_url(tag.as_ref()));
    assert_eq!(rejection(&token), IdentityRejection::AlgorithmNotAllowed);
}

#[test]
fn idn_3_4_an_algorithm_outside_the_list_of_the_issuer_is_rejected() {
    let token = token(
        rsa(),
        &header("RS256", "partner-1"),
        &claims_with(&json!({"iss": PARTNERS})),
    );
    assert_eq!(rejection(&token), IdentityRejection::AlgorithmNotAllowed);
}

#[test]
fn idn_3_5_jwk_and_jku_headers_with_a_key_of_the_attacker_are_ignored() {
    let attacker = ed25519(99);
    let mut forged = header("EdDSA", "ed-1");
    forged["jwk"] = attacker.jwk("ed-1");
    forged["jku"] = json!("https://attacker.example/keys");
    forged["x5u"] = json!("https://attacker.example/cert");
    assert_eq!(
        rejection(&token(&attacker, &forged, &claims())),
        IdentityRejection::SignatureInvalid
    );
    forged["kid"] = json!("attacker-1");
    forged["jwk"] = attacker.jwk("attacker-1");
    assert_eq!(
        rejection(&token(&attacker, &forged, &claims())),
        IdentityRejection::KeyUnknown
    );
}

#[test]
fn idn_3_5_a_token_without_kid_or_with_an_unknown_kid_is_rejected() {
    let signer = company_signer();
    let no_kid = token(&signer, &json!({"alg": "EdDSA"}), &claims());
    assert_eq!(rejection(&no_kid), IdentityRejection::KeyUnknown);
    let unknown = token(&signer, &header("EdDSA", "ed-9"), &claims());
    assert_eq!(rejection(&unknown), IdentityRejection::KeyUnknown);
    let other_issuer = token(&signer, &header("EdDSA", "partner-1"), &claims());
    assert_eq!(rejection(&other_issuer), IdentityRejection::KeyUnknown);
}

#[test]
fn idn_3_6_a_signature_altered_by_one_byte_is_rejected() {
    let valid = company_token(&claims());
    let (input, signature) = valid.rsplit_once('.').unwrap();
    let mut bytes = base64::decode_url(signature).unwrap();
    bytes[10] ^= 0x01;
    let altered = format!("{input}.{}", base64::encode_url(&bytes));
    assert_eq!(rejection(&altered), IdentityRejection::SignatureInvalid);
}

#[test]
fn idn_3_6_content_altered_with_the_original_signature_is_rejected() {
    let valid = company_token(&claims());
    let parts: Vec<&str> = valid.split('.').collect();
    let changed = encode_part(&claims_with(&json!({"sub": "mallory"})));
    let altered = format!("{}.{changed}.{}", parts[0], parts[2]);
    assert_eq!(rejection(&altered), IdentityRejection::SignatureInvalid);
}

#[test]
fn idn_3_6_the_key_type_must_correspond_to_the_algorithm() {
    let mismatched = token(&company_signer(), &header("ES256", "ed-1"), &claims());
    assert_eq!(rejection(&mismatched), IdentityRejection::SignatureInvalid);
    let rsa_as_ec = token(es256(), &header("ES256", "rsa-1"), &claims());
    assert_eq!(rejection(&rsa_as_ec), IdentityRejection::SignatureInvalid);
}

#[test]
fn idn_3_6_a_key_that_declares_its_algorithm_is_used_only_with_it() {
    let mut declared = rsa().jwk("rsa-ps");
    declared["alg"] = json!("PS256");
    let source = keys().with(issuer_id("company"), key_set(&[declared]));
    let validator = JwtValidator::new(settings(), source);
    let pkcs1 = AccessToken::new(token(rsa(), &header("RS256", "rsa-ps"), &claims()));
    assert_eq!(
        validator.validate(&pkcs1, None, at(NOW)),
        Err(IdentityRejection::SignatureInvalid)
    );
    let pss = AccessToken::new(token(rsa(), &header("PS256", "rsa-ps"), &claims()));
    assert!(validator.validate(&pss, None, at(NOW)).is_ok());
}

#[test]
fn idn_3_6_every_default_algorithm_verifies() {
    for (signer, alg, kid) in [
        (rsa(), "RS256", "rsa-1"),
        (rsa(), "PS256", "rsa-1"),
        (es256(), "ES256", "ec-1"),
    ] {
        let validated = validate(&token(signer, &header(alg, kid), &claims()));
        assert!(validated.is_ok(), "{alg}");
    }
    assert!(validate(&company_token(&claims())).is_ok());
}

#[test]
fn idn_3_7_a_valid_token_issued_for_another_service_is_rejected() {
    let other = company_token(&claims_with(&json!({"aud": "https://other.test.example"})));
    assert_eq!(rejection(&other), IdentityRejection::AudienceMismatch);
    let missing = company_token(&claims_with(&json!({"aud": null})));
    assert_eq!(rejection(&missing), IdentityRejection::AudienceMismatch);
    let listed = company_token(&claims_with(
        &json!({"aud": ["https://other.test.example", RESOURCE]}),
    ));
    assert!(validate(&listed).is_ok());
}

#[test]
fn idn_3_7_an_identity_token_of_the_same_issuer_is_rejected_by_audience() {
    let identity_token = company_token(&claims_with(
        &json!({"aud": "bi-portal", "azp": "bi-portal", "nonce": "n-1"}),
    ));
    assert_eq!(
        rejection(&identity_token),
        IdentityRejection::AudienceMismatch
    );
}

#[test]
fn idn_3_7_an_issuer_may_expect_its_own_audience() {
    let partner = |aud: &str| {
        let claims = claims_with(&json!({"iss": PARTNERS, "aud": aud}));
        token(&partner_signer(), &header("EdDSA", "partner-1"), &claims)
    };
    assert!(validate(&partner(PARTNERS_AUDIENCE)).is_ok());
    assert_eq!(
        rejection(&partner(RESOURCE)),
        IdentityRejection::AudienceMismatch
    );
}

#[test]
fn idn_3_8_a_token_expired_61_s_ago_with_a_tolerance_of_60_s_is_rejected() {
    let token = company_token(&claims_with(&json!({"exp": NOW - 61, "iat": NOW - 600})));
    assert_eq!(rejection(&token), IdentityRejection::TokenExpired);
    let edge = company_token(&claims_with(&json!({"exp": NOW - 60, "iat": NOW - 600})));
    assert_eq!(rejection(&edge), IdentityRejection::TokenExpired);
}

#[test]
fn idn_3_8_a_token_expired_59_s_ago_with_a_tolerance_of_60_s_is_accepted() {
    let token = company_token(&claims_with(&json!({"exp": NOW - 59, "iat": NOW - 600})));
    assert!(validate(&token).is_ok());
}

#[test]
fn idn_3_8_nbf_or_iat_in_the_future_is_rejected() {
    let not_before = company_token(&claims_with(&json!({"nbf": NOW + 61})));
    assert_eq!(rejection(&not_before), IdentityRejection::TokenNotYetValid);
    let tolerated = company_token(&claims_with(&json!({"nbf": NOW + 60})));
    assert!(validate(&tolerated).is_ok());
    let issued = company_token(&claims_with(&json!({"iat": NOW + 61})));
    assert_eq!(rejection(&issued), IdentityRejection::TokenNotYetValid);
}

#[test]
fn idn_3_8_no_exp_is_rejected_as_expired() {
    let missing = company_token(&claims_with(&json!({"exp": null})));
    assert_eq!(rejection(&missing), IdentityRejection::TokenExpired);
}

#[test]
fn idn_3_2_a_numeric_date_of_another_json_type_is_malformed() {
    for name in ["exp", "nbf", "iat"] {
        for value in [json!("1800000600"), json!(true), json!([1])] {
            let token = company_token(&claims_with(&json!({ name: value })));
            assert_eq!(
                rejection(&token),
                IdentityRejection::TokenMalformed,
                "{name} {value}"
            );
        }
    }
}

#[test]
fn idn_3_8_fractional_numeric_dates_are_compared_at_their_exact_value() {
    let seconds = |offset: f64| serde_json::Number::from_f64(1_800_000_000.0 + offset).unwrap();
    let accepted = company_token(&claims_with(
        &json!({"exp": seconds(-59.5), "iat": seconds(-600.25)}),
    ));
    assert_eq!(
        validate(&accepted).unwrap().identity.expires_at,
        at_nanoseconds(1_799_999_940_500_000_000)
    );
    let expired = company_token(&claims_with(
        &json!({"exp": seconds(-60.0), "iat": seconds(-600.25)}),
    ));
    assert_eq!(rejection(&expired), IdentityRejection::TokenExpired);
    let early = company_token(&claims_with(&json!({"nbf": seconds(60.5)})));
    assert_eq!(rejection(&early), IdentityRejection::TokenNotYetValid);
    let lifetime = company_token(&claims_with(
        &json!({"iat": seconds(-60.0), "exp": seconds(3540.5)}),
    ));
    assert_eq!(
        rejection(&lifetime),
        IdentityRejection::TokenLifetimeTooLong
    );
    let hour = company_token(&claims_with(
        &json!({"iat": seconds(-60.5), "exp": seconds(3539.5)}),
    ));
    assert!(validate(&hour).is_ok());
}

#[test]
fn idn_3_9_a_lifetime_of_30_days_is_rejected() {
    let token = company_token(&claims_with(
        &json!({"iat": NOW - 60, "exp": NOW - 60 + 30 * 86_400}),
    ));
    assert_eq!(rejection(&token), IdentityRejection::TokenLifetimeTooLong);
    let hour = company_token(&claims_with(
        &json!({"iat": NOW - 60, "exp": NOW - 60 + 3600}),
    ));
    assert!(validate(&hour).is_ok());
}

#[test]
fn idn_3_10_no_sub_or_a_sub_of_the_wrong_length_is_rejected() {
    for sub in [json!(null), json!(""), json!("s".repeat(201))] {
        let token = company_token(&claims_with(&json!({ "sub": sub })));
        assert_eq!(
            rejection(&token),
            IdentityRejection::SubjectInvalid,
            "{sub}"
        );
    }
    assert!(
        validate(&company_token(&claims_with(
            &json!({"sub": "s".repeat(200)})
        )))
        .is_ok()
    );
}

#[test]
fn idn_3_11_typ_must_be_at_jwt_when_the_issuer_requires_it() {
    let text = CONFIGURATION.replacen(
        "advertise = true",
        "advertise = true\nrequire_at_jwt = true",
        1,
    );
    let settings = accipiter_identity::IdentitySettings::from_raw(raw(&text)).unwrap();
    let validator = JwtValidator::new(settings, keys());
    let check = |typ: Option<&str>| {
        let mut header = header("EdDSA", "ed-1");
        if let Some(typ) = typ {
            header["typ"] = json!(typ);
        }
        validator.validate(
            &AccessToken::new(token(&company_signer(), &header, &claims())),
            None,
            at(NOW),
        )
    };
    assert!(check(Some("at+jwt")).is_ok());
    assert!(check(Some("application/at+jwt")).is_ok());
    assert!(check(Some("AT+JWT")).is_ok());
    assert!(check(Some("Application/AT+jwt")).is_ok());
    assert_eq!(check(Some("at+jwt ")), Err(IdentityRejection::TokenType));
    assert_eq!(check(Some("JWT")), Err(IdentityRejection::TokenType));
    assert_eq!(check(None), Err(IdentityRejection::TokenType));
    let lenient = validate(&token(
        &company_signer(),
        &json!({"alg": "EdDSA", "kid": "ed-1", "typ": "JWT"}),
        &claims(),
    ));
    assert!(lenient.is_ok());
}

#[test]
fn idn_3_12_the_same_token_and_instant_give_the_same_result_on_every_run() {
    let token = AccessToken::new(company_token(&claims()));
    let validator = validator();
    let first = validator.validate(&token, None, at(NOW));
    for _ in 0..5 {
        assert_eq!(validator.validate(&token, None, at(NOW)), first);
        assert_eq!(
            validator.validate(&token, None, at(NOW + 10_000)),
            Err(IdentityRejection::TokenExpired)
        );
    }
    assert!(first.is_ok());
}

#[test]
fn idn_1_2_validation_reads_no_key_before_the_issuer_and_algorithm_are_checked() {
    let validator = counting(Some(keys()));
    for text in [
        "not a token".to_owned(),
        company_token(&claims_with(
            &json!({"iss": "https://login.attacker.example"}),
        )),
        token(&company_signer(), &header("ES512", "ed-1"), &claims()),
    ] {
        assert!(
            validator
                .validate(&AccessToken::new(text), None, at(NOW))
                .is_err()
        );
    }
    assert_eq!(validator.keys_calls(), 0);
}

#[test]
fn idn_1_3_an_injected_internal_failure_is_rejected_never_accepted() {
    let validator = counting(None);
    let token = AccessToken::new(company_token(&claims()));
    assert_eq!(
        validator.validate(&token, None, at(NOW)),
        Err(IdentityRejection::KeysUnavailable)
    );
}

#[test]
fn idn_1_7_a_rejection_never_contains_the_token() {
    let token = company_token(&claims_with(&json!({"aud": "https://other.test.example"})));
    let rejection = rejection(&token);
    let shown = [
        format!("{rejection}"),
        format!("{rejection:?}"),
        format!("{:?}", AccessToken::new(token.clone())),
    ];
    for text in shown {
        for part in token.split('.') {
            assert!(!text.contains(part), "{text}");
        }
    }
}

trait CallCount {
    fn keys_calls(&self) -> usize;
}

impl CallCount for JwtValidator<CountingKeys> {
    fn keys_calls(&self) -> usize {
        self.key_source().calls.load(Ordering::SeqCst)
    }
}

#[test]
fn idn_3_2_an_iss_of_another_json_type_is_malformed() {
    for iss in [json!(42), json!([COMPANY]), json!({"url": COMPANY})] {
        let token = company_token(&claims_with(&json!({ "iss": iss })));
        assert_eq!(
            rejection(&token),
            IdentityRejection::TokenMalformed,
            "{iss}"
        );
    }
}

#[test]
fn idn_3_2_a_kid_of_another_json_type_is_malformed() {
    for kid in [json!(1), json!(["ed-1"]), json!(true)] {
        let header = json!({"alg": "EdDSA", "kid": kid});
        let token = token(&company_signer(), &header, &claims());
        assert_eq!(
            rejection(&token),
            IdentityRejection::TokenMalformed,
            "{kid}"
        );
    }
}

#[test]
fn idn_3_2_an_aud_of_another_json_type_is_malformed() {
    for aud in [
        json!(42),
        json!({"aud": RESOURCE}),
        json!([RESOURCE, 7]),
        json!([null]),
    ] {
        let token = company_token(&claims_with(&json!({ "aud": aud })));
        assert_eq!(
            rejection(&token),
            IdentityRejection::TokenMalformed,
            "{aud}"
        );
    }
}

#[test]
fn idn_3_2_a_sub_of_another_json_type_is_malformed() {
    for sub in [json!(42), json!(["alice"]), json!(false)] {
        let token = company_token(&claims_with(&json!({ "sub": sub })));
        assert_eq!(
            rejection(&token),
            IdentityRejection::TokenMalformed,
            "{sub}"
        );
    }
}

#[test]
fn idn_3_2_a_typ_of_another_json_type_is_malformed_when_it_is_read() {
    let text = CONFIGURATION.replacen(
        "advertise = true",
        "advertise = true\nrequire_at_jwt = true",
        1,
    );
    let settings = accipiter_identity::IdentitySettings::from_raw(raw(&text)).unwrap();
    let validator = JwtValidator::new(settings, keys());
    for typ in [json!(1), json!(["at+jwt"])] {
        let header = json!({"alg": "EdDSA", "kid": "ed-1", "typ": typ});
        let token = AccessToken::new(token(&company_signer(), &header, &claims()));
        assert_eq!(
            validator.validate(&token, None, at(NOW)),
            Err(IdentityRejection::TokenMalformed),
            "{typ}"
        );
    }
}
