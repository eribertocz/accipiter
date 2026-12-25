//! Plain HTTP on one computer, end to end (API-2.2a, IDN-2.4c): a query with a token of an issuer
//! at `http://localhost`, and the same file accepted by `accipiter check` and `accipiter probe`.

use std::net::TcpListener;

use super::*;
use crate::configuration::check;

#[path = "../../../../tests/common/issuer.rs"]
mod issuer;

// Covers: doors/api/transport.md#2a
#[test]
fn api_2_2a_a_query_with_a_token_of_an_issuer_of_this_computer_is_answered() {
    let issuer = issuer::LocalIssuer::start();
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let resource = format!("http://localhost:{port}");
    let text = format!(
        "[identity]\nresource = \"{resource}\"\n[[identity.issuers]]\nid = \"company\"\n\
         issuer = \"{}\"\nmax_scopes = [\"accipiter:query\"]\n\
         roles_claim = \"roles\"\nroles_allow = [\"analyst\"]\n\
         [doors.api]\nenabled = true\nlisten = \"127.0.0.1:{port}\"\n",
        issuer.address
    );
    let Some((mut configuration, publications, worker)) = serving("one-computer") else {
        return;
    };
    let root = configuration.secrets_directory.as_ref().unwrap().parent();
    let file = [root.unwrap().join("accipiter.toml")];
    let development = std::fs::read_to_string(&file[0]).unwrap();
    std::fs::write(&file[0], development.replace(DEVELOPMENT, &text)).unwrap();
    let schema = &reference_schema().schema;
    assert_eq!(check(&file, schema).text(), "ok\n");
    let declared = load(&file, schema).unwrap();
    configuration.identity = declared.identity;
    configuration.door = declared.door;
    let replica = Replica::start(configuration, publications, worker);
    let clock = SystemClock::new();
    assert_eq!(crate::probe::run(&clock, clock.now_monotonic(), &file), 0);
    let token = issuer.token(&resource, "accipiter:query");
    let (_, receipt) = json_query(replica.address, &token);
    assert!(verifies(&receipt));
    replica.stop();
}
