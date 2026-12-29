use super::super::defaults;
use super::super::door::DoorDeclaration;
use super::super::form::form_findings;
use super::super::settings::build;
use super::super::{Configuration, GENERAL_LIMITS, MERGUS_CATALOG, SESSION_KEYS, STARTUP_KEYS};
use super::{DeclaredMcpDoor, Table, TlsDeclaration};

/// The API door behind equipment that encrypts, and the MCP door with the keys every one needs.
const API: &str = "enabled = true\nlisten = \"127.0.0.1:8443\"\n[doors.api.tls]\nmode = \"upstream\"\nforwarded_for_header = \"X-Forwarded-For\"\n";
const MCP_KEYS: &str =
    "enabled = true\nresource = \"https://m.test.example/mcp\"\nlisten = \"127.0.0.1:8444\"\n";

/// A configuration whose `[identity]` starts with `identity`, whose `[doors.api]` holds `api` and
/// whose `[doors.mcp]` holds `mcp`.
fn table(identity: &str, api: &str, mcp: &str) -> Table {
    let issuer = "[[identity.issuers]]\nid = \"company\"\nissuer = \"https://i.test.example\"\n\
                  jwks_uri = \"https://i.test.example/keys\"\nuser_type = \"internal\"\n\
                  lane = \"screen\"\nadvertise = true\nmax_scopes = []\n";
    let mut table = format!(
        "{identity}{issuer}[doors.api]\n{api}[doors.mcp]\n{mcp}{GENERAL_LIMITS}\
         {MERGUS_CATALOG}{STARTUP_KEYS}{SESSION_KEYS}"
    )
    .parse()
    .unwrap();
    defaults::apply(&mut table);
    table
}

/// `[identity]` of an installation of `environment` whose resource identifier is `resource`.
fn identity(environment: &str, resource: &str) -> String {
    let development = environment == "development";
    format!(
        "environment = \"{environment}\"\n{}[identity]\nresource = \"{resource}\"\n\
         dev_issuer = {development}\n",
        super::super::BUSINESS_TIME_ZONE
    )
}

fn https(mcp: &str) -> Table {
    table(&identity("production", "https://a.test.example"), API, mcp)
}

fn problems(table: &Table) -> Vec<(String, String)> {
    let mut found = form_findings(table);
    if found.is_empty() {
        found = build(table).err().unwrap_or_default();
    }
    let mut found: Vec<_> = found
        .into_iter()
        .map(|(key, problem)| (key, problem.message()))
        .collect();
    found.sort();
    found
}

fn declared(table: &Table) -> Configuration {
    assert_eq!(problems(table), []);
    build(table).unwrap()
}

fn mcp(configuration: Configuration) -> Option<DeclaredMcpDoor> {
    match configuration.door {
        DoorDeclaration::On(door) => door.mcp,
        DoorDeclaration::Off => None,
    }
}

fn refused(key: &str, message: &str) -> Vec<(String, String)> {
    vec![(format!("doors.mcp.{key}"), message.to_owned())]
}

#[test]
fn mcp_1_5_a_door_that_is_not_on_is_not_checked() {
    for mcp_keys in [
        "",
        "enabled = false\n",
        "inline_max_rows = 0\n",
        "listen = \"none\"\n",
    ] {
        assert!(mcp(declared(&https(mcp_keys))).is_none(), "{mcp_keys}");
    }
}

#[test]
fn mcp_1_5_the_door_needs_the_api_door() {
    let off = API.replace("enabled = true", "enabled = false");
    let identity = identity("production", "https://a.test.example");
    let found = problems(&table(&identity, &off, MCP_KEYS));
    assert_eq!(found, refused("enabled", "value not allowed"));
}

#[test]
fn mcp_1_5_a_door_that_is_on_needs_its_resource_and_its_address() {
    let found = problems(&https("enabled = true\n"));
    let mut expected = refused("listen", "required");
    expected.append(&mut refused("resource", "required"));
    assert_eq!(found, expected);
}

#[test]
fn mcp_4_3_and_mcp_2_3_each_limit_has_its_range() {
    let cases = [
        ("inline_max_rows", ["1", "10000"], ["0", "10001"]),
        (
            "inline_max_bytes",
            ["\"1KB\"", "\"8MB\""],
            ["\"1023B\"", "\"9MB\""],
        ),
        ("tools_ttl_seconds", ["0", "86400"], ["-1", "86401"]),
    ];
    for (key, taken, not_taken) in cases {
        for value in taken {
            declared(&https(&format!("{MCP_KEYS}{key} = {value}\n")));
        }
        for value in not_taken {
            let found = problems(&https(&format!("{MCP_KEYS}{key} = {value}\n")));
            assert_eq!(found, refused(key, "value not allowed"), "{value}");
        }
    }
}

#[test]
fn mcp_2_3_the_list_of_tools_is_kept_for_an_hour_unless_declared() {
    let ttl = |keys: &str| mcp(declared(&https(keys))).unwrap().tools_ttl.as_secs();
    assert_eq!(ttl(MCP_KEYS), 3600);
    assert_eq!(ttl(&format!("{MCP_KEYS}tools_ttl_seconds = 5\n")), 5);
}

#[test]
fn mcp_4_3_a_result_has_500_rows_and_256_kib_at_most_unless_declared() {
    let inline = |keys: &str| {
        let inline = mcp(declared(&https(keys))).unwrap().inline;
        (inline.max_rows, inline.max_bytes)
    };
    assert_eq!(inline(MCP_KEYS), (500, 256 * 1024));
    let keys = format!("{MCP_KEYS}inline_max_rows = 7\ninline_max_bytes = \"2KB\"\n");
    assert_eq!(inline(&keys), (7, 2048));
}

#[test]
fn mcp_2_1_the_address_is_another_one_than_that_of_the_api_door() {
    let same = MCP_KEYS.replace(":8444", ":8443");
    assert_eq!(
        problems(&https(&same)),
        refused("listen", "value not allowed")
    );
    let two_keys = MCP_KEYS.replace(
        "listen = \"127.0.0.1:8444\"",
        "listen_address = \"127.0.0.1\"\nlisten_port = 8443",
    );
    let found = problems(&https(&two_keys));
    assert_eq!(found, refused("listen_address", "value not allowed"));
    let other = declared(&https(&two_keys.replace("8443", "8444")));
    assert_eq!(
        mcp(other).unwrap().listen,
        "127.0.0.1:8444".parse().unwrap()
    );
}

#[test]
fn mcp_2_1_the_tls_is_that_of_the_api_door_unless_the_door_declares_its_own() {
    let inherited = mcp(declared(&https(MCP_KEYS))).unwrap();
    assert!(!inherited.owns_tls);
    assert!(matches!(
        inherited.tls,
        TlsDeclaration::Upstream {
            forwarded_for_header: Some(_)
        }
    ));
    let own = mcp(declared(&https(&format!(
        "{MCP_KEYS}[doors.mcp.tls]\nmode = \"upstream\"\n"
    ))))
    .unwrap();
    assert!(own.owns_tls);
    assert!(matches!(
        own.tls,
        TlsDeclaration::Upstream {
            forwarded_for_header: None
        }
    ));
    let tls = |keys: &str| problems(&https(&format!("{MCP_KEYS}[doors.mcp.tls]\n{keys}")));
    assert_eq!(tls(""), refused("tls.mode", "required"));
    assert_eq!(
        tls("mode = \"none\"\n"),
        refused(
            "tls.mode",
            "value not allowed, expected one of: direct, upstream"
        )
    );
    assert_eq!(
        tls("mode = \"direct\"\nprivate_key = \"secret:k\"\n"),
        refused("tls.certificate", "required")
    );
    assert_eq!(
        tls("mode = \"upstream\"\nforwarded_for_header = \"a b\"\n"),
        refused("tls.forwarded_for_header", "value not allowed")
    );
}

#[test]
fn mcp_2_4a_the_resource_is_an_address_of_its_own() {
    let with = |resource: &str| {
        problems(&https(
            &MCP_KEYS.replace("https://m.test.example/mcp", resource),
        ))
    };
    let not_allowed = refused("resource", "value not allowed");
    assert_eq!(with("https://a.test.example"), not_allowed);
    assert_eq!(with("https://a.test.example/mcp"), []);
    for resource in ["https://m.test.example/other", "http://127.0.0.1:8444/mcp"] {
        assert!(!with(resource).is_empty(), "{resource}");
    }
}

#[test]
fn mcp_2_4a_the_issuers_know_the_resource_only_when_the_door_is_on() {
    let on = declared(&https(MCP_KEYS));
    assert_eq!(
        on.identity.mcp_resource(),
        Some("https://m.test.example/mcp")
    );
    let off = MCP_KEYS.replace("enabled = true", "enabled = false");
    assert_eq!(declared(&https(&off)).identity.mcp_resource(), None);
}

#[test]
fn mcp_2_5_an_origin_that_is_not_one_is_refused() {
    let found = problems(&https(&format!("{MCP_KEYS}allowed_origins = [\"*\"]\n")));
    assert_eq!(
        found,
        refused("allowed_origins[0]", "wildcard origin not allowed")
    );
}

#[test]
fn mcp_2_1a_without_encryption_the_door_listens_on_this_computer_only() {
    let api = "enabled = true\nlisten = \"127.0.0.1:8443\"\n";
    let one = identity("production", "http://localhost:8443");
    let keys =
        "enabled = true\nresource = \"http://localhost:8444/mcp\"\nlisten = \"127.0.0.1:8444\"\n";
    assert!(mcp(declared(&table(&one, api, keys))).is_some());
    let everywhere = keys.replace("127.0.0.1", "0.0.0.0");
    assert_eq!(
        problems(&table(&one, api, &everywhere)),
        refused("listen", "plain HTTP listens only on the local interface")
    );
    let encrypted = format!("{keys}[doors.mcp.tls]\nmode = \"upstream\"\n");
    assert_eq!(
        problems(&table(&one, api, &encrypted)),
        refused("tls", "value not allowed")
    );
    let development = identity("development", "https://a.test.example");
    assert_eq!(
        problems(&table(&development, API, &everywhere)),
        refused(
            "listen",
            "development mode listens only on the local interface"
        )
    );
}
