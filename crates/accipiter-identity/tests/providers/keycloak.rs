//! The invented realm of the tests in Keycloak, created through its admin API (TST-3.2).

#![cfg(test)]

use serde_json::{Value, json};

use super::http::Request;
use super::{OTHER_AUDIENCE, RESOURCE, admin_password, user_password};

pub const BASE: &str = "http://127.0.0.1:8080";
pub const REALM: &str = "accipiter-test";
pub const USER: &str = "alice";

/// The clients of the realm. Each has the audience mapper for `identity.resource`, except
/// `OTHER`, whose tokens are for another service.
pub const PUBLIC: &str = "accipiter-test-public";
pub const OTHER: &str = "accipiter-test-other";
pub const WITHOUT_SUBJECT: &str = "accipiter-test-no-subject";
pub const MACHINE: &str = "accipiter-test-machine";
pub const DPOP: &str = "accipiter-test-dpop";
/// The confidential client Accipiter authenticates with at the introspection endpoint (IDN-9.5).
pub const INTROSPECTION: &str = "accipiter-test-introspection";

/// The admin API of the realm, with a token of the master realm.
pub struct Admin {
    token: String,
}

impl Admin {
    pub fn sign_in() -> Self {
        let address = format!("{BASE}/realms/master/protocol/openid-connect/token");
        let password = admin_password();
        let response = Request::new("POST", &address)
            .form(&[
                ("grant_type", "password"),
                ("client_id", "admin-cli"),
                ("username", "admin"),
                ("password", &password),
            ])
            .send();
        let token = response.json("admin token")["access_token"]
            .as_str()
            .unwrap()
            .to_owned();
        Self { token }
    }

    fn address(path: &str) -> String {
        format!("{BASE}/admin/realms/{REALM}{path}")
    }

    pub fn get(&self, path: &str) -> Value {
        Request::new("GET", &Self::address(path))
            .bearer(&self.token)
            .send()
            .json(path)
    }

    pub fn send(&self, method: &str, path: &str, body: &Value) {
        Request::new(method, &Self::address(path))
            .bearer(&self.token)
            .json(body)
            .send()
            .success(path);
    }

    pub fn delete(&self, path: &str) {
        Request::new("DELETE", &Self::address(path))
            .bearer(&self.token)
            .send()
            .success(path);
    }

    /// Deletes the realm of an earlier run, if any, and creates it again.
    fn create_realm(&self) {
        let address = format!("{BASE}/admin/realms/{REALM}");
        Request::new("DELETE", &address).bearer(&self.token).send();
        Request::new("POST", &format!("{BASE}/admin/realms"))
            .bearer(&self.token)
            .json(&json!({"realm": REALM, "enabled": true}))
            .send()
            .success("realm");
        let mut profile = self.get("/users/profile");
        profile["unmanagedAttributePolicy"] = json!("ENABLED");
        self.send("PUT", "/users/profile", &profile);
    }

    /// The internal id of the client `client_id`.
    pub fn client(&self, client_id: &str) -> String {
        let found = self.get(&format!("/clients?clientId={client_id}"));
        found[0]["id"].as_str().unwrap().to_owned()
    }

    /// The internal id of the client scope `name`.
    fn client_scope(&self, name: &str) -> String {
        let scopes = self.get("/client-scopes");
        let scope = scopes
            .as_array()
            .unwrap()
            .iter()
            .find(|scope| scope["name"] == name);
        scope.unwrap()["id"].as_str().unwrap().to_owned()
    }
}

fn audience_mapper(audience: &str) -> Value {
    json!({
        "name": "audience", "protocol": "openid-connect", "protocolMapper": "oidc-audience-mapper",
        "config": {"included.custom.audience": audience, "access.token.claim": "true",
                   "id.token.claim": "false"},
    })
}

fn zone_mapper() -> Value {
    json!({
        "name": "zone", "protocol": "openid-connect",
        "protocolMapper": "oidc-usermodel-attribute-mapper",
        "config": {"user.attribute": "zone", "claim.name": "zone", "jsonType.label": "String",
                   "access.token.claim": "true", "id.token.claim": "false"},
    })
}

/// A client with direct access grants (public) or with a service account (confidential).
fn client(client_id: &str, audience: &str, public: bool, attributes: &Value) -> Value {
    json!({
        "clientId": client_id, "enabled": true, "publicClient": public,
        "directAccessGrantsEnabled": public, "serviceAccountsEnabled": !public,
        "standardFlowEnabled": false, "attributes": attributes,
        "protocolMappers": [audience_mapper(audience), zone_mapper()],
    })
}

fn create_scopes_and_roles(admin: &Admin) {
    for scope in ["accipiter:query", "accipiter:admin"] {
        let attributes = json!({"include.in.token.scope": "true",
                                "display.on.consent.screen": "false"});
        let body = json!({"name": scope, "protocol": "openid-connect", "attributes": attributes});
        admin.send("POST", "/client-scopes", &body);
    }
    for role in ["zone_analyst", "intruder"] {
        admin.send("POST", "/roles", &json!({"name": role}));
    }
}

fn create_clients(admin: &Admin) {
    let none = json!({});
    let dpop = json!({"dpop.bound.access.tokens": "true"});
    let clients = [
        client(PUBLIC, RESOURCE, true, &none),
        client(OTHER, OTHER_AUDIENCE, true, &none),
        client(WITHOUT_SUBJECT, RESOURCE, true, &none),
        client(MACHINE, RESOURCE, false, &none),
        client(DPOP, RESOURCE, true, &dpop),
        client(INTROSPECTION, RESOURCE, false, &none),
    ];
    for body in &clients {
        admin.send("POST", "/clients", body);
    }
    let scopes = [
        admin.client_scope("accipiter:query"),
        admin.client_scope("accipiter:admin"),
    ];
    for client_id in [PUBLIC, OTHER, WITHOUT_SUBJECT, MACHINE, DPOP] {
        let id = admin.client(client_id);
        for scope in &scopes {
            admin.send(
                "PUT",
                &format!("/clients/{id}/default-client-scopes/{scope}"),
                &none,
            );
        }
    }
    let id = admin.client(WITHOUT_SUBJECT);
    let basic = admin.client_scope("basic");
    admin.delete(&format!("/clients/{id}/default-client-scopes/{basic}"));
}

/// Creates the user, with the `zone` attribute and both realm roles; returns its `sub`.
fn create_user(admin: &Admin) -> String {
    let credential = json!({"type": "password", "value": user_password(), "temporary": false});
    let user = json!({
        "username": USER, "enabled": true, "email": "alice@test.example", "emailVerified": true,
        "firstName": "Alice", "lastName": "Tester", "attributes": {"zone": ["north"]},
        "credentials": [credential],
    });
    admin.send("POST", "/users", &user);
    let found = admin.get(&format!("/users?username={USER}&exact=true"));
    let id = found[0]["id"].as_str().unwrap().to_owned();
    let roles: Vec<Value> = ["zone_analyst", "intruder"]
        .iter()
        .map(|role| admin.get(&format!("/roles/{role}")))
        .collect();
    admin.send(
        "POST",
        &format!("/users/{id}/role-mappings/realm"),
        &json!(roles),
    );
    id
}

/// Creates the realm, its clients and its user; returns the `sub` of the user.
pub fn set_up() -> String {
    let admin = Admin::sign_in();
    admin.create_realm();
    create_scopes_and_roles(&admin);
    create_clients(&admin);
    create_user(&admin)
}

/// The token endpoint of the realm.
pub fn token_endpoint() -> String {
    format!("{BASE}/realms/{REALM}/protocol/openid-connect/token")
}

/// The token response of the user through `client_id`, with an optional `DPoP` proof.
pub fn user_tokens(client_id: &str, scope: Option<&str>, proof: Option<String>) -> Value {
    let password = user_password();
    let mut fields = vec![
        ("grant_type", "password"),
        ("client_id", client_id),
        ("username", USER),
        ("password", password.as_str()),
    ];
    if let Some(scope) = scope {
        fields.push(("scope", scope));
    }
    let endpoint = token_endpoint();
    let mut request = Request::new("POST", &endpoint).form(&fields);
    if let Some(proof) = proof {
        request = request.header("dpop", proof);
    }
    request.send().json(client_id)
}

/// The client-credentials token of the confidential client.
pub fn machine_token() -> String {
    let admin = Admin::sign_in();
    let id = admin.client(MACHINE);
    let secret = admin.get(&format!("/clients/{id}/client-secret"))["value"]
        .as_str()
        .unwrap()
        .to_owned();
    let fields = [
        ("grant_type", "client_credentials"),
        ("client_id", MACHINE),
        ("client_secret", secret.as_str()),
    ];
    let response = Request::new("POST", &token_endpoint()).form(&fields).send();
    response.json(MACHINE)["access_token"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The introspection endpoint of the realm (RFC 7662).
pub fn introspection_endpoint() -> String {
    format!("{BASE}/realms/{REALM}/protocol/openid-connect/token/introspect")
}

/// The client secret of the introspection client, which Keycloak generated.
pub fn introspection_secret() -> String {
    let admin = Admin::sign_in();
    let id = admin.client(INTROSPECTION);
    admin.get(&format!("/clients/{id}/client-secret"))["value"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A fresh access token of the user through the public client, in a session of its own.
pub fn fresh_user_token() -> String {
    user_tokens(PUBLIC, None, None)["access_token"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Revokes the access token `token` of the public client (RFC 7009).
pub fn revoke(token: &str) {
    let fields = [
        ("token", token),
        ("token_type_hint", "access_token"),
        ("client_id", PUBLIC),
    ];
    let address = format!("{BASE}/realms/{REALM}/protocol/openid-connect/revoke");
    Request::new("POST", &address)
        .form(&fields)
        .send()
        .success("keycloak revocation");
}
