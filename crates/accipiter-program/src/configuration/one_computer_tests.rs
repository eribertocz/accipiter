//! Every combination of the address of the installation, development mode, the address of the door
//! and the address of an issuer: only those of API-2.2a and IDN-2.4c start with plain HTTP.

use toml::Table;

use super::form::form_findings;
use super::problem::Problem;
use super::settings::build;

/// What the installation asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Https,
    OneComputer,
    /// An `http://` address that is not the one of API-2.2a.
    OtherHttp,
    Development,
    /// Development mode with the address of API-2.2a, which it does not accept.
    DevelopmentWithHttp,
}

/// Where an address of an issuer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Issuer {
    Https,
    ThisComputer,
    Elsewhere,
}

const ASKED: [(Asked, &str); 10] = [
    (Asked::Https, "https://a.test.example"),
    (Asked::Https, "https://localhost:8443"),
    (Asked::OneComputer, "http://localhost:8443"),
    (Asked::OneComputer, "http://localhost:8443/data"),
    (Asked::OtherHttp, "http://localhost"),
    (Asked::OtherHttp, "http://localhost:8444"),
    (Asked::OtherHttp, "http://127.0.0.1:8443"),
    (Asked::OtherHttp, "http://a.test.example:8443"),
    (Asked::Development, "https://a.test.example"),
    (Asked::DevelopmentWithHttp, "http://localhost:8443"),
];

/// The addresses of a door, and whether they are loopback.
const DOORS: [(&str, bool); 8] = [
    ("127.0.0.1", true),
    ("127.8.0.1", true),
    ("[::1]", true),
    ("0.0.0.0", false),
    ("[::]", false),
    ("192.0.2.7", false),
    ("[::ffff:127.0.0.1]", false),
    ("[2001:db8::7]", false),
];

const ISSUERS: [(Issuer, &str); 8] = [
    (Issuer::Https, "https://login.test.example"),
    (Issuer::Https, "https://localhost:8445"),
    (Issuer::ThisComputer, "http://localhost:8445"),
    (Issuer::ThisComputer, "http://127.0.0.1:8445"),
    (Issuer::ThisComputer, "http://[::1]:8445"),
    (Issuer::Elsewhere, "http://login.test.example"),
    (Issuer::Elsewhere, "http://0.0.0.0:8445"),
    (Issuer::Elsewhere, "http://localhost.test.example:8445"),
];

/// The keys that hold an address of an issuer.
const ISSUER_KEYS: [&str; 3] = ["issuer", "jwks_uri", "introspection.endpoint"];

/// The configuration of one combination, with `tls` as its section of TLS.
fn table(asked: Asked, resource: &str, door: &str, key: &str, issuer: &str, tls: &str) -> Table {
    let development = matches!(asked, Asked::Development | Asked::DevelopmentWithHttp);
    let environment = if development {
        "development"
    } else {
        "production"
    };
    let address = |name: &str| {
        if name == key {
            issuer
        } else {
            "https://i.test.example"
        }
    };
    format!(
        "environment = \"{environment}\"\n{}[identity]\nresource = \"{resource}\"\n\
         dev_issuer = {development}\n[[identity.issuers]]\nid = \"company\"\nissuer = \"{}\"\n\
         jwks_uri = \"{}\"\nuser_type = \"internal\"\nlane = \"screen\"\n\
         advertise = true\nmax_scopes = []\n[identity.issuers.introspection]\n\
         client_id = \"a\"\nendpoint = \"{}\"\nclient_secret = \"secret:a\"\n\
         [doors.api]\nenabled = true\nlisten = \"{door}:8443\"\n{tls}{}{}{}{}",
        super::BUSINESS_TIME_ZONE,
        address(ISSUER_KEYS[0]),
        address(ISSUER_KEYS[1]),
        address(ISSUER_KEYS[2]),
        super::GENERAL_LIMITS,
        super::MERGUS_CATALOG,
        super::STARTUP_KEYS,
        super::SESSION_KEYS
    )
    .parse()
    .unwrap()
}

/// The problems of `table`, in the order of their keys: those of the form, or else those of the
/// settings.
fn problems(table: &Table) -> Vec<(String, &'static str, String)> {
    let mut found = form_findings(table);
    if found.is_empty() {
        found = build(table).err().unwrap_or_default();
    }
    let mut found: Vec<_> = found
        .into_iter()
        .map(|(key, problem): (String, Problem)| (key, problem.rule(), problem.message()))
        .collect();
    found.sort();
    found
}

/// The keys whose problems stop the start of a combination, in order.
fn expected(asked: Asked, loopback: bool, key: &str, issuer: Issuer) -> Vec<String> {
    let mut keys = Vec::new();
    let local_only = matches!(
        asked,
        Asked::OneComputer | Asked::Development | Asked::DevelopmentWithHttp
    );
    if local_only && !loopback {
        keys.push("doors.api.listen".to_owned());
    }
    let issuer_accepted = match issuer {
        Issuer::Https => true,
        Issuer::ThisComputer => local_only,
        Issuer::Elsewhere => local_only && asked != Asked::OneComputer,
    };
    if !issuer_accepted {
        keys.push(format!("identity.issuers[0].{key}"));
    }
    if matches!(asked, Asked::OtherHttp | Asked::DevelopmentWithHttp) {
        keys.push("identity.resource".to_owned());
    }
    keys
}

#[test]
fn api_2_2a_only_the_combinations_of_the_rule_start_without_encryption() {
    let mut started = 0;
    for (asked, resource) in ASKED {
        let tls = match asked {
            Asked::Https => "[doors.api.tls]\nmode = \"upstream\"\n",
            _ => "",
        };
        for (door, loopback) in DOORS {
            for (issuer, address) in ISSUERS {
                for key in ISSUER_KEYS {
                    let table = table(asked, resource, door, key, address, tls);
                    let found: Vec<String> =
                        problems(&table).into_iter().map(|(key, ..)| key).collect();
                    let combination = format!("{asked:?} {resource} {door} {key} {address}");
                    assert_eq!(
                        found,
                        expected(asked, loopback, key, issuer),
                        "{combination}"
                    );
                    if asked == Asked::OneComputer && found.is_empty() {
                        started += 1;
                    }
                }
            }
        }
    }
    // Two addresses, three loopback doors, five issuer addresses and three keys.
    assert_eq!(started, 2 * 3 * 5 * 3);
}

#[test]
fn idn_2_4c_each_problem_of_one_computer_names_its_rule_and_its_message() {
    let one_computer = |door, key, issuer, tls| {
        let asked = Asked::OneComputer;
        problems(&table(
            asked,
            "http://localhost:8443",
            door,
            key,
            issuer,
            tls,
        ))
    };
    let elsewhere = "http://login.test.example";
    let https = |key: &str, rule| {
        let key = format!("identity.issuers[0].{key}");
        vec![(key, rule, "HTTPS required".to_owned())]
    };
    assert_eq!(
        one_computer("[::1]", "issuer", elsewhere, ""),
        https("issuer", "IDN-2.4")
    );
    assert_eq!(
        one_computer("[::1]", "jwks_uri", elsewhere, ""),
        https("jwks_uri", "IDN-2.4")
    );
    let endpoint = ISSUER_KEYS[2];
    assert_eq!(
        one_computer("[::1]", endpoint, elsewhere, ""),
        https(endpoint, "IDN-9.5")
    );
    let tls = "[doors.api.tls]\nforwarded_for_header = \"X-Forwarded-For\"\n";
    let found = one_computer("0.0.0.0", "issuer", "http://localhost:8445", tls);
    let message = "plain HTTP listens only on the local interface".to_owned();
    let expected = [
        ("doors.api.listen".to_owned(), "API-2.2a", message),
        (
            "doors.api.tls".to_owned(),
            "API-2.2a",
            "value not allowed".to_owned(),
        ),
    ];
    assert_eq!(found, expected);
}

#[test]
fn api_2_2a_a_section_of_tls_is_not_allowed_with_the_door_off_either() {
    let resource = "http://localhost:8443";
    let https = "https://login.test.example";
    let tls = "[doors.api.tls]\nmode = \"direct\"\n";
    let mut table = table(
        Asked::OneComputer,
        resource,
        "0.0.0.0",
        "issuer",
        https,
        tls,
    );
    let api = table["doors"]["api"].as_table_mut().unwrap();
    api.insert("enabled".to_owned(), false.into());
    let expected = (
        "doors.api.tls".to_owned(),
        "API-2.2a",
        "value not allowed".to_owned(),
    );
    assert_eq!(problems(&table), [expected]);
}
