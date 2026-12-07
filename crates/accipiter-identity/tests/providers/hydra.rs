//! The invented client of the tests in Ory Hydra, created through its admin API (TST-3.2).

#![cfg(test)]

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::json;

use super::RESOURCE;
use super::http::Request;

pub const PUBLIC: &str = "http://127.0.0.1:4444";
pub const ADMIN: &str = "http://127.0.0.1:4445";

/// The introspection endpoint of Hydra, on its admin port (RFC 7662).
pub const INTROSPECTION_ENDPOINT: &str = "http://127.0.0.1:4445/admin/oauth2/introspect";

/// Held around every request of the tests that writes to Hydra: the delete-then-create of a
/// client, the issuance of a token (Hydra stores its session) and the revocation of a token.
/// Hydra's database rejects a write that overlaps another one with a conflict (status 400), so
/// the tests of one binary write to Hydra one at a time. `cargo test` runs the test binaries one
/// after another, so a lock of the process is enough. Reads, such as discovery and
/// introspection, are not serialized, and the tests otherwise run in parallel.
static WRITES: Mutex<()> = Mutex::new(());

/// Takes the lock of the writes to Hydra. A test that panicked while holding it only failed its
/// own write, so a poisoned lock is taken over.
fn one_write_at_a_time() -> MutexGuard<'static, ()> {
    WRITES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A client-credentials client of Hydra.
pub struct HydraClient {
    pub client_id: String,
    secret: String,
}

impl HydraClient {
    /// Creates the client `client_id`, allowed both audiences; deletes one of an earlier run.
    ///
    /// The deletion and the creation are one write, serialized by `WRITES`.
    pub fn create(client_id: &str, audiences: &[&str]) -> Self {
        let _one_at_a_time = one_write_at_a_time();
        let existing = format!("{ADMIN}/admin/clients/{client_id}");
        Request::new("DELETE", &existing).send();
        let body = json!({
            "client_id": client_id,
            "client_name": "accipiter-test",
            "grant_types": ["client_credentials"],
            "response_types": ["token"],
            "scope": "accipiter:query accipiter:admin",
            "audience": audiences,
            "token_endpoint_auth_method": "client_secret_post",
        });
        let created = Request::new("POST", &format!("{ADMIN}/admin/clients"))
            .json(&body)
            .send()
            .json("hydra client");
        Self {
            client_id: created["client_id"].as_str().unwrap().to_owned(),
            secret: created["client_secret"].as_str().unwrap().to_owned(),
        }
    }

    /// A client-credentials access token for `audience`; the issuance is serialized by `WRITES`.
    pub fn token(&self, audience: &str) -> String {
        let _one_at_a_time = one_write_at_a_time();
        let fields = [
            ("grant_type", "client_credentials"),
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.secret.as_str()),
            ("scope", "accipiter:query accipiter:admin"),
            ("audience", audience),
        ];
        let response = Request::new("POST", &format!("{PUBLIC}/oauth2/token"))
            .form(&fields)
            .send();
        response.json("hydra token")["access_token"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A client-credentials access token for `identity.resource`.
    pub fn resource_token(&self) -> String {
        self.token(RESOURCE)
    }

    /// The client secret, which Hydra generated.
    pub fn secret(&self) -> &str {
        &self.secret
    }

    /// Revokes the access token `token` of this client (RFC 7009); serialized by `WRITES`.
    pub fn revoke(&self, token: &str) {
        let _one_at_a_time = one_write_at_a_time();
        let fields = [
            ("token", token),
            ("token_type_hint", "access_token"),
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.secret.as_str()),
        ];
        Request::new("POST", &format!("{PUBLIC}/oauth2/revoke"))
            .form(&fields)
            .send()
            .success("hydra revocation");
    }
}
