//! Invented keys, tokens and configuration for the tests of the identity component.

#![cfg(test)]
#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use accipiter_contracts::base64;
use accipiter_identity::{
    ConfigurationError, Environment, IdentitySettings, InstallationTransport, JwtValidator, KeySet,
    KeySource, KeysUnavailable, RawIdentitySection, StaticKeySource,
};
use accipiter_ports::{
    AccessToken, IdentityRejection, IssuerId, TokenValidator, UtcTimestamp, ValidatedIdentity,
};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rsa::{KeyPair as RsaKeyPair, KeySize};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair, RSA_PKCS1_SHA256,
    RSA_PSS_SHA256,
};
use serde_json::{Value, json};

/// The instant of the tests, in Unix seconds.
pub const NOW: i64 = 1_800_000_000;

/// Whether the tests run in the binary `plain_http_on_one_computer`, where the installation and
/// its issuers use plain HTTP on one computer (API-2.2a, IDN-2.4c). Every other binary uses HTTPS.
const ONE_COMPUTER: bool = matches!(
    env!("CARGO_CRATE_NAME").as_bytes(),
    b"plain_http_on_one_computer"
);

/// The port of the API door in the address of an installation on one computer.
const DOOR_PORT: u16 = 8443;

/// The address these tests run with: `one_computer` with plain HTTP on one computer, and `https`
/// otherwise.
pub const fn address(https: &'static str, one_computer: &'static str) -> &'static str {
    if ONE_COMPUTER { one_computer } else { https }
}

/// The transport of the installation of the tests.
pub const TRANSPORT: InstallationTransport = if ONE_COMPUTER {
    InstallationTransport::OneComputer
} else {
    InstallationTransport::Https
};

pub const RESOURCE: &str = address("https://accipiter.test.example", "http://localhost:8443");
pub const COMPANY: &str = address(
    "https://login.test.example/realms/internal",
    "http://localhost:8445/realms/internal",
);
pub const PARTNERS: &str = address(
    "https://login.test.example/realms/partners",
    "http://localhost:8445/realms/partners",
);
pub const PARTNERS_AUDIENCE: &str = "https://accipiter.partners.test.example";

pub const CONFIGURATION: &str = r#"
[identity]
resource = "https://accipiter.test.example"

[[identity.issuers]]
id = "company"
issuer = "https://login.test.example/realms/internal"
user_type = "internal"
lane = "screen"
advertise = true
max_scopes = ["accipiter:discover", "accipiter:query", "accipiter:admin"]
roles_claim = "realm_access.roles"
roles_allow = ["zone_analyst", "auditor"]
machine_clients = ["weekly-report"]

[identity.issuers.roles_map]
"bi-analyst" = "zone_analyst"

[identity.issuers.attributes]
zone = "zone"
level = "profile.level"

[[identity.issuers]]
id = "partners"
issuer = "https://login.test.example/realms/partners"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:discover", "accipiter:query"]
expected_audience = "https://accipiter.partners.test.example"
"#;

#[derive(serde::Deserialize)]
struct Document {
    identity: RawIdentitySection,
}

/// Reads the `[identity]` section of a configuration text, with the addresses of the
/// installation and of its provider that these tests run with.
pub fn raw(text: &str) -> RawIdentitySection {
    let text = text
        .replace("https://accipiter.test.example", RESOURCE)
        .replace(
            "https://login.test.example",
            address("https://login.test.example", "http://localhost:8445"),
        );
    toml::from_str::<Document>(&text).unwrap().identity
}

/// Checks `raw` for `environment` with the transport it asks for.
pub fn checked(
    raw: RawIdentitySection,
    environment: Environment,
) -> Result<IdentitySettings, Vec<ConfigurationError>> {
    let transport = InstallationTransport::read(&raw.resource, raw.dev_issuer, Some(DOOR_PORT));
    IdentitySettings::check_with(raw, environment, transport)
}

/// The settings of the configuration text `text`, in production.
pub fn settings_of(text: &str) -> IdentitySettings {
    checked(raw(text), Environment::Production).unwrap()
}

pub fn settings() -> IdentitySettings {
    settings_of(CONFIGURATION)
}

/// A signing key of the tests.
pub enum Signer {
    Ed25519(Ed25519KeyPair),
    Es256(EcdsaKeyPair),
    Rsa(RsaKeyPair),
}

pub fn ed25519(seed: u8) -> Signer {
    Signer::Ed25519(Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap())
}

pub fn es256() -> &'static Signer {
    static KEY: OnceLock<Signer> = OnceLock::new();
    KEY.get_or_init(|| {
        Signer::Es256(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap())
    })
}

pub fn rsa() -> &'static Signer {
    static KEY: OnceLock<Signer> = OnceLock::new();
    KEY.get_or_init(|| Signer::Rsa(RsaKeyPair::generate(KeySize::Rsa2048).unwrap()))
}

/// Reads one DER element at the start of `input`: its content and what follows it.
fn der_element(input: &[u8]) -> (&[u8], &[u8]) {
    let first = usize::from(input[1]);
    let (length, start) = if first < 0x80 {
        (first, 2)
    } else {
        let count = first - 0x80;
        let length = input[2..2 + count]
            .iter()
            .fold(0, |sum, byte| sum * 256 + usize::from(*byte));
        (length, 2 + count)
    };
    (&input[start..start + length], &input[start + length..])
}

fn unsigned(integer: &[u8]) -> &[u8] {
    if integer.len() > 1 && integer[0] == 0 {
        &integer[1..]
    } else {
        integer
    }
}

impl Signer {
    /// The public JWK of this key, with `kid`.
    pub fn jwk(&self, kid: &str) -> Value {
        match self {
            Self::Ed25519(key) => json!({
                "kty": "OKP", "crv": "Ed25519", "kid": kid,
                "x": base64::encode_url(key.public_key().as_ref()),
            }),
            Self::Es256(key) => {
                let point = key.public_key().as_ref();
                json!({
                    "kty": "EC", "crv": "P-256", "kid": kid,
                    "x": base64::encode_url(&point[1..33]), "y": base64::encode_url(&point[33..65]),
                })
            }
            Self::Rsa(key) => {
                let (sequence, _) = der_element(key.public_key().as_ref());
                let (modulus, rest) = der_element(sequence);
                let (exponent, _) = der_element(rest);
                json!({
                    "kty": "RSA", "kid": kid,
                    "n": base64::encode_url(unsigned(modulus)), "e": base64::encode_url(unsigned(exponent)),
                })
            }
        }
    }

    /// Signs `message` with `alg` (`PS256` selects PSS for an RSA key).
    pub fn sign(&self, alg: &str, message: &[u8]) -> Vec<u8> {
        let hashed = digest(&SHA256, message);
        match self {
            Self::Ed25519(key) => key.sign(message).as_ref().to_vec(),
            Self::Es256(key) => key.sign_digest(&hashed).unwrap().as_ref().to_vec(),
            Self::Rsa(key) => {
                let mut signature = vec![0; key.public_modulus_len()];
                let padding = if alg == "PS256" {
                    &RSA_PSS_SHA256
                } else {
                    &RSA_PKCS1_SHA256
                };
                key.sign_digest(padding, &hashed, &mut signature).unwrap();
                signature
            }
        }
    }
}

pub fn encode_part(value: &Value) -> String {
    base64::encode_url(&serde_json::to_vec(value).unwrap())
}

/// A compact JWS of `header` and `claims`, signed by `signer`.
pub fn token(signer: &Signer, header: &Value, claims: &Value) -> String {
    let input = format!("{}.{}", encode_part(header), encode_part(claims));
    let alg = header["alg"].as_str().unwrap_or("");
    let signature = signer.sign(alg, input.as_bytes());
    format!("{input}.{}", base64::encode_url(&signature))
}

pub fn header(alg: &str, kid: &str) -> Value {
    json!({"alg": alg, "kid": kid})
}

/// Valid claims of the company issuer.
pub fn claims() -> Value {
    json!({
        "iss": COMPANY,
        "sub": "alice",
        "aud": RESOURCE,
        "exp": NOW + 600,
        "iat": NOW - 60,
        "scope": "accipiter:query",
    })
}

/// Merges `changes` into the valid claims; a `null` removes the claim.
pub fn claims_with(changes: &Value) -> Value {
    let mut claims = claims();
    for (name, value) in changes.as_object().unwrap() {
        if value.is_null() {
            claims.as_object_mut().unwrap().remove(name);
        } else {
            claims[name] = value.clone();
        }
    }
    claims
}

pub fn company_signer() -> Signer {
    ed25519(1)
}

pub fn partner_signer() -> Signer {
    ed25519(2)
}

pub fn key_set(entries: &[Value]) -> KeySet {
    let document = json!({ "keys": entries });
    KeySet::from_json(&serde_json::to_vec(&document).unwrap()).unwrap()
}

pub fn issuer_id(text: &str) -> IssuerId {
    IssuerId::new(text.to_owned()).unwrap()
}

/// The keys of both issuers: Ed25519 `ed-1`, ES256 `ec-1` and RSA `rsa-1` for the company, and
/// Ed25519 `partner-1` for the partners.
pub fn keys() -> StaticKeySource {
    let company = key_set(&[
        company_signer().jwk("ed-1"),
        es256().jwk("ec-1"),
        rsa().jwk("rsa-1"),
    ]);
    let partners = key_set(&[partner_signer().jwk("partner-1")]);
    StaticKeySource::new()
        .with(issuer_id("company"), company)
        .with(issuer_id("partners"), partners)
}

/// A key source that counts its calls, or always fails.
pub struct CountingKeys {
    pub inner: Option<StaticKeySource>,
    pub calls: AtomicUsize,
}

impl KeySource for CountingKeys {
    fn keys(&self, issuer: &IssuerId) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.as_ref().ok_or(KeysUnavailable)?.keys(issuer)
    }
}

pub fn validator() -> JwtValidator<StaticKeySource> {
    JwtValidator::new(settings(), keys())
}

pub fn at(seconds: i64) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * 1_000_000_000)
}

pub fn at_nanoseconds(nanoseconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(nanoseconds)
}

pub fn validate(token: &str) -> Result<ValidatedIdentity, IdentityRejection> {
    validator().validate(&AccessToken::new(token.to_owned()), None, at(NOW))
}

/// A token of the company issuer, signed with `ed-1`, with these claims.
pub fn company_token(claims: &Value) -> String {
    token(&company_signer(), &header("EdDSA", "ed-1"), claims)
}

pub fn rejection(token: &str) -> IdentityRejection {
    validate(token).unwrap_err()
}
