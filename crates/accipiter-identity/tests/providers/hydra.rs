//! The invented client of the tests in Ory Hydra, created through its admin API (TST-3.2).

#![cfg(test)]

use std::sync::{Mutex, PoisonError};

use serde_json::json;

use super::RESOURCE;
use super::http::Request;

pub const PUBLIC: &str = "http://127.0.0.1:4444";
pub const ADMIN: &str = "http://127.0.0.1:4445";

/// The introspection endpoint of Hydra, on its admin port (RFC 7662).
pub const INTROSPECTION_ENDPOINT: &str = "http://127.0.0.1:4445/admin/oauth2/introspect";

/// Held around the delete-then-create of a client, so the tests of one binary create Hydra
/// clients one at a time: Hydra's database rejects concurrent client creation with a
/// serialization conflict. `cargo test` runs the test binaries one after another, so a lock
/// of the process is enough. Other requests to Hydra are not serialized.
static CLIENT_CREATION: Mutex<()> = Mutex::new(());

/// A client-credentials client of Hydra.
pub struct HydraClient {
    pub client_id: String,
    secret: String,
}

impl HydraClient {
    /// Creates the client `client_id`, allowed both audiences; deletes one of an earlier run.
    ///
    /// Creations are serialized by `CLIENT_CREATION`. A test that panicked while holding the
    /// lock only failed its own creation, so a poisoned lock is taken over.
    pub fn create(client_id: &str, audiences: &[&str]) -> Self {
        let _one_at_a_time = CLIENT_CREATION
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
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

    /// A client-credentials access token for `audience`.
    pub fn token(&self, audience: &str) -> String {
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

    /// Revokes the access token `token` of this client (RFC 7009).
    pub fn revoke(&self, token: &str) {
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
