//! The identity of the isolation tests: the test issuer of development mode, which issues the
//! five profiles of one issuer, and a second declared issuer, `partners`, whose key the test
//! holds and whose tokens the real validator checks (TST-2.4a, decision on #383). A third one,
//! `suppliers`, is of external users, and `partners` declares a client of agents: only the tests
//! of the lanes use them (LIM-2.2, LIM-2.2a).

use std::sync::Arc;

use accipiter_contracts::base64;
use accipiter_core::{DevelopmentTokenIssuer, SeededRandomness};
use accipiter_identity::{
    DevelopmentIssuer, DevelopmentKeySource, Environment, IdentitySettings, JwtValidator, KeySet,
    RawIdentitySection, StaticKeySource,
};
use accipiter_ports::{Clock, IssuerId, SystemClock};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

/// The resource of the replica: the audience of every token and of every ticket.
pub const RESOURCE: &str = "https://a.test.example";

/// The resource of its MCP door: the audience of the tokens for that door (MCP-2.4b).
pub const MCP_RESOURCE: &str = "https://a.test.example/mcp";

/// The `iss` of the second issuer.
const PARTNERS: &str = "https://login.partners.test.example";

/// The `iss` of the issuer of external users.
const SUPPLIERS: &str = "https://login.suppliers.test.example";

/// The `iss` of the issuer that requires `DPoP`.
const BOUND: &str = "https://login.bound.test.example";

/// The client of `partners` whose requests are those of agents (LIM-2.2a).
pub const AGENT_CLIENT: &str = "assistant";

/// The `kid` of the key of the second issuer.
const PARTNER_KID: &str = "partner-1";

/// The seed of the invented key of the second issuer.
const PARTNER_SEED: [u8; 32] = [0x5a; 32];

/// The `[identity]` section of the replica: development mode, and the declared issuers. Their roles
/// come from `roles` and their attribute `region` from the claim of the same name.
fn section() -> String {
    format!(
        r#"resource = "{RESOURCE}"
dev_issuer = true

[[issuers]]
id = "partners"
issuer = "{PARTNERS}"
user_type = "internal"
lane = "screen"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
roles_claim = "roles"
agent_clients = ["{AGENT_CLIENT}"]

[issuers.attributes]
region = "region"

[[issuers]]
id = "suppliers"
issuer = "{SUPPLIERS}"
user_type = "external"
lane = "external"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
roles_claim = "roles"

[issuers.attributes]
region = "region"

[[issuers]]
id = "bound"
issuer = "{BOUND}"
user_type = "internal"
lane = "screen"
advertise = false
algorithms = ["EdDSA"]
max_scopes = ["accipiter:query"]
sender_constraint = "dpop"
"#
    )
}

/// The checked identity settings of the replica.
fn settings() -> IdentitySettings {
    let raw: RawIdentitySection = toml::from_str(&section()).unwrap();
    let settings = IdentitySettings::check(raw, Environment::Development).unwrap();
    settings.with_mcp_resource(MCP_RESOURCE.to_owned())
}

fn partner_key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&PARTNER_SEED).unwrap()
}

/// The keys of the second issuer, as its key set would publish them.
fn partner_keys() -> KeySet {
    let key = json!({"kty": "OKP", "crv": "Ed25519", "kid": PARTNER_KID,
                     "x": base64::encode_url(partner_key().public_key().as_ref())});
    KeySet::from_json(json!({"keys": [key]}).to_string().as_bytes()).unwrap()
}

/// The test issuer, generated from `seed`, and the real validator, which trusts it and the
/// second issuer.
pub fn identity(
    seed: u64,
) -> (
    Arc<dyn DevelopmentTokenIssuer>,
    JwtValidator<DevelopmentKeySource<StaticKeySource>>,
) {
    let settings = settings();
    let issuer = DevelopmentIssuer::generate(&settings, &SeededRandomness::new(seed))
        .unwrap()
        .unwrap();
    let partners = IssuerId::new("partners".to_owned()).unwrap();
    let suppliers = IssuerId::new("suppliers".to_owned()).unwrap();
    let bound = IssuerId::new("bound".to_owned()).unwrap();
    let keys = StaticKeySource::new()
        .with(partners, partner_keys())
        .with(suppliers, partner_keys())
        .with(bound, partner_keys());
    let keys = issuer.key_source(keys);
    (Arc::new(issuer), JwtValidator::new(settings, keys))
}

fn encode(value: &Value) -> String {
    base64::encode_url(&serde_json::to_vec(value).unwrap())
}

/// A token of the second issuer for the identity `fixture`, valid for ten minutes.
pub fn partner_token(fixture: &Value) -> String {
    token(PARTNERS, fixture, None)
}

/// As [`partner_token`], given to the client `client`.
pub fn partner_token_of(fixture: &Value, client: &str) -> String {
    token(PARTNERS, fixture, Some(client))
}

/// A token of the issuer of external users for the identity `fixture`.
pub fn supplier_token(fixture: &Value) -> String {
    token(SUPPLIERS, fixture, None)
}

/// A token of `issuer` for the identity `fixture`, given to `client`.
fn token(issuer: &str, fixture: &Value, client: Option<&str>) -> String {
    let now = now();
    let scopes: Vec<&str> = fixture["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scope| scope.as_str().unwrap())
        .collect();
    let mut claims = json!({
        "iss": issuer, "sub": fixture["subject"], "aud": RESOURCE,
        "iat": now - 5, "exp": now + 600, "scope": scopes.join(" "),
        "roles": fixture["roles"], "region": fixture["attributes"]["region"],
    });
    if let Some(client) = client {
        claims["client_id"] = json!(client);
    }
    signed(&claims)
}

/// The seconds of the present instant.
fn now() -> i64 {
    let now = SystemClock::new().now_utc().unix_nanoseconds();
    i64::try_from(now.div_euclid(1_000_000_000)).unwrap()
}

/// The compact JWS of `header` and `claims`, signed with the key of the second issuer.
fn compact(header: &Value, claims: &Value) -> String {
    let input = format!("{}.{}", encode(header), encode(claims));
    let signature = partner_key().sign(input.as_bytes());
    format!("{input}.{}", base64::encode_url(signature.as_ref()))
}

/// The token of `claims`, signed with the key of the second issuer.
fn signed(claims: &Value) -> String {
    compact(&json!({"alg": "EdDSA", "kid": PARTNER_KID}), claims)
}

/// The digest of `text`, as `DPoP` writes it.
fn digest_of(text: &str) -> String {
    base64::encode_url(digest(&SHA256, text.as_bytes()).as_ref())
}

/// The key of the client that holds the `DPoP`-bound tokens, as a proof embeds it.
fn client_key() -> Value {
    json!({"crv": "Ed25519", "kty": "OKP",
           "x": base64::encode_url(partner_key().public_key().as_ref())})
}

/// A token for the MCP door bound to the key of the client, of the issuer that requires `DPoP` or,
/// if not `required`, of the second issuer (IDN-10.4).
pub fn bound_token(required: bool) -> String {
    let now = now();
    signed(&json!({
        "iss": if required { BOUND } else { PARTNERS }, "sub": "bound-1", "aud": MCP_RESOURCE,
        "iat": now - 5, "exp": now + 600, "scope": "accipiter:query",
        "cnf": {"jkt": digest_of(&client_key().to_string())},
    }))
}

/// A token of the second issuer for the MCP door, bound to no key.
pub fn unbound_token() -> String {
    let now = now();
    signed(&json!({
        "iss": PARTNERS, "sub": "unbound-1", "aud": MCP_RESOURCE,
        "iat": now - 5, "exp": now + 600, "scope": "accipiter:query",
    }))
}

/// A valid proof of the client for a `POST` to the MCP door with `token` (RFC 9449).
pub fn proof(token: &str) -> String {
    let header = json!({"typ": "dpop+jwt", "alg": "EdDSA", "jwk": client_key()});
    let claims = json!({"jti": digest_of(token), "htm": "POST", "htu": MCP_RESOURCE,
                        "iat": now(), "ath": digest_of(token)});
    compact(&header, &claims)
}
