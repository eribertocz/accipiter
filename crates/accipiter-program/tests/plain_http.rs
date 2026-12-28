//! Plain HTTP on one computer (API-2.2a, IDN-2.4c), as the real binary answers it: what
//! `accipiter check` refuses, and a replica that serves without a certificate.

#[cfg(test)]
mod common;

use common::installation::Installation;
use common::issuer::LocalIssuer;
use common::served::Served;

/// The line of level `warn` of every start.
const WARNING: &str = "plain HTTP on this computer only: no other computer can connect";

/// A proxy where nothing listens: a request through it fails.
const PROXY: &str = "http://127.0.0.1:9";

/// The variables that name a proxy, which Accipiter never uses (IDN-2.4c).
const PROXIES: [(&str, &str); 3] = [
    ("http_proxy", PROXY),
    ("HTTP_PROXY", PROXY),
    ("ALL_PROXY", PROXY),
];

/// An installation with plain HTTP on one computer that trusts `issuer`.
#[cfg(test)]
fn on_one_computer(name: &str, issuer: &str) -> Installation {
    let mut installation = Installation::new(name);
    let resource = format!("http://localhost:{}", installation.address.port());
    installation.change("environment = \"development\"\n", "");
    installation.change(
        "resource = \"https://a.test.example\"\ndev_issuer = true\n",
        &format!(
            "resource = \"{resource}\"\n[[identity.issuers]]\nid = \"company\"\n\
             issuer = \"{issuer}\"\nmax_scopes = [\"accipiter:query\", \"accipiter:admin\"]\n"
        ),
    );
    installation
}

/// The report of `accipiter check` of `installation`, which must not start either.
#[cfg(test)]
fn refused(installation: &Installation) -> String {
    let check = installation.run(&["check", "--config", "accipiter.toml"]);
    assert_eq!(check.status, 1, "{}", check.stdout);
    let serve = installation.run(&["serve", "--config", "accipiter.toml"]);
    assert_eq!(serve.status, 1);
    assert_eq!(common::messages_of(&serve.stdout), check.stdout);
    common::without_lines(&check.stdout)
}

/// The report of the one problem `message` on `key`, which breaks `rule`.
#[cfg(test)]
fn problem(key: &str, message: &str, rule: &str) -> String {
    format!("accipiter.toml: {key}: {message} ({rule})\nACC_ADM_CONFIG_INVALID\n")
}

// Covers: doors/api/transport.md#2b
#[test]
fn api_2_2a_a_door_that_listens_elsewhere_does_not_start() {
    let mut installation = on_one_computer("plain-everywhere", "http://localhost:9");
    installation.change("\"127.0.0.1\"", "\"0.0.0.0\"");
    assert_eq!(
        refused(&installation),
        problem(
            "doors.api.listen_address",
            "plain HTTP listens only on the local interface",
            "API-2.2a"
        )
    );
}

// Covers: doors/api/transport.md#2c
#[test]
fn api_2_2a_no_other_http_address_is_accepted() {
    let mut installation = on_one_computer("plain-address", "https://login.test.example");
    let port = installation.address.port();
    let mut current = format!("\"http://localhost:{port}\"");
    for other in [
        format!("http://127.0.0.1:{port}"),
        format!("http://[::1]:{port}"),
        format!("http://my-computer:{port}"),
        "http://localhost".to_owned(),
        format!("http://localhost:{}", port + 1),
    ] {
        let next = format!("\"{other}\"");
        installation.change(&current, &next);
        assert_eq!(
            refused(&installation),
            problem("identity.resource", "HTTPS required", "IDN-11.2"),
            "{other}"
        );
        current = next;
    }
}

// Covers: doors/api/transport.md#2d
#[test]
fn api_2_2a_a_section_of_tls_is_not_allowed() {
    let mut installation = on_one_computer("plain-tls", "http://localhost:9");
    let without = installation.configuration.clone();
    for section in ["", "mode = \"upstream\"\n", "mode = \"direct\"\n"] {
        installation.configuration = format!("{without}[doors.api.tls]\n{section}");
        installation.configure();
        assert_eq!(
            refused(&installation),
            problem("doors.api.tls", "value not allowed", "API-2.2a"),
            "{section}"
        );
    }
}

// Covers: behavior/identity/attack-catalog.md#46
#[test]
fn idn_2_4c_an_http_issuer_of_another_computer_does_not_start() {
    let installation = on_one_computer("plain-issuer", "http://login.company.example");
    assert_eq!(
        refused(&installation),
        problem("identity.issuers[0].issuer", "HTTPS required", "IDN-2.4")
    );
}

// Covers: behavior/identity/attack-catalog.md#49
#[test]
fn idn_2_4c_an_http_issuer_needs_plain_http_on_one_computer() {
    let mut installation = on_one_computer("https-local-issuer", "http://localhost:8445");
    let resource = format!("http://localhost:{}", installation.address.port());
    installation.change(&resource, "https://a.test.example");
    installation
        .configuration
        .push_str("[doors.api.tls]\nmode = \"upstream\"\n");
    installation.configure();
    assert_eq!(
        refused(&installation),
        problem("identity.issuers[0].issuer", "HTTPS required", "IDN-2.4")
    );
}

/// `POST /v1/query` without a question, with `token`.
#[cfg(test)]
fn query(token: &str) -> String {
    format!(
        "POST /v1/query HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
    )
}

// Covers: doors/api/transport.md#2a
#[test]
fn api_2_2a_a_replica_on_one_computer_serves_without_a_certificate() {
    let issuer = LocalIssuer::start();
    let installation = on_one_computer("plain-serves", &issuer.address);
    let port = installation.address.port();
    let resource = format!("http://localhost:{port}");
    let check = installation.run(&["check", "--config", "accipiter.toml"]);
    assert_eq!((check.stdout.as_str(), check.status), ("ok\n", 0));
    let served = Served::start_with(&installation, installation.root(), &PROXIES);
    let probe = installation.run(&["probe", "--config", "accipiter.toml"]);
    assert_eq!((probe.stdout.as_str(), probe.status), ("", 0));

    let anonymous =
        served.exchange("GET /v1/catalog HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(anonymous.starts_with("HTTP/1.1 401"), "{anonymous}");
    let metadata = format!("resource_metadata=\"{resource}/.well-known/oauth-protected-resource\"");
    assert!(anonymous.contains(&metadata), "{anonymous}");
    let document = served.exchange(
        "GET /.well-known/oauth-protected-resource HTTP/1.1\r\nHost: localhost\r\n\
         Connection: close\r\n\r\n",
    );
    assert!(
        document.contains(&format!("\"resource\":\"{resource}\"")),
        "{document}"
    );

    let accepted = served.exchange(&query(&issuer.token(&resource, "accipiter:query")));
    assert!(
        accepted.starts_with("HTTP/1.1 400"),
        "past identity: {accepted}"
    );
    let foreign = served.exchange(&query(
        &issuer.token("http://localhost:1", "accipiter:query"),
    ));
    assert!(foreign.starts_with("HTTP/1.1 401"), "{foreign}");

    installation.write_secret("token", &issuer.token(&resource, "accipiter:admin"));
    let admin = installation.run(&[
        "admin",
        "--server",
        &resource,
        "--token-file",
        "files/token",
        "models",
        "list",
    ]);
    assert_eq!(admin.status, 0, "{}", admin.stdout);

    let ended = served.stop();
    assert_eq!(ended.status, Some(0));
    let warnings: Vec<_> = common::lines(&ended.stderr)
        .into_iter()
        .filter(|line| line["message"] == WARNING)
        .collect();
    assert_eq!(warnings.len(), 1, "{}", ended.stderr);
    assert_eq!(warnings[0]["level"], "warn");
}

#[test]
fn idn_6_2a_the_simulator_shows_the_scopes_that_are_in_both_claims() {
    let issuer = LocalIssuer::start();
    let mut installation = on_one_computer("plain-both-claims", &issuer.address);
    let token = issuer.token(
        &format!("http://localhost:{}", installation.address.port()),
        "accipiter:query accipiter:admin",
    );
    installation.write_secret("token", &token);
    let explained = |installation: &Installation| {
        let explain = ["identity", "explain", "--config", "accipiter.toml"];
        let command = [&explain[..], &["--token-file", "files/token"]].concat();
        let ended = installation.run(&command);
        assert_eq!(ended.status, 0, "{}", ended.stdout);
        ended.stdout
    };
    let one = explained(&installation);
    let both = "\"scopes\":[\"accipiter:query\",\"accipiter:admin\"]";
    assert!(one.contains(both), "{one}");
    let setting = "id = \"company\"\nscope_claim = \"permissions\"\nscopes_in_both_claims = true\n";
    installation.change("id = \"company\"\n", setting);
    let result = explained(&installation);
    assert!(
        result.contains("\"scopes\":[\"accipiter:query\"]"),
        "{result}"
    );
    assert!(result.contains("\ndropped_scopes: []\n"), "{result}");

    installation.change("scope_claim = \"permissions\"\n", "");
    let key = "identity.issuers[0].scope_claim";
    assert_eq!(refused(&installation), problem(key, "required", "ADM-2.9"));
}
