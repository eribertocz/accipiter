//! Plain HTTP on one computer: every connection stays on this computer (IDN-2.4c).

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Mutex;

use accipiter_ports::{AccessToken, IdentityRejection, TestClock, TokenValidator, UtcTimestamp};

use super::*;
use crate::{Environment, FetchedKeySource, IdentitySettings, JwtValidator, RawIdentitySection};

/// A transport for one computer in which every name resolves as `resolve` says.
fn one_computer(resolve: Resolve) -> HyperTransport {
    let transport = HyperTransport::new(InstallationTransport::OneComputer, None).unwrap();
    HyperTransport {
        resolve,
        ..transport
    }
}

/// Every name is this computer, at an address that is not loopback. A connection to it reaches a
/// listener on every interface.
fn not_loopback(_: &str, port: u16) -> Vec<SocketAddr> {
    vec![SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))]
}

/// An address that is not loopback, one where nothing listens, and then the right one. The second
/// differs in its port: not every system has a second loopback address.
fn several(_: &str, port: u16) -> Vec<SocketAddr> {
    vec![
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
    ]
}

/// Serves plain HTTP at `ip`, answering `{}`; returns its port and the requests received.
fn serve(ip: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind((ip, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&received);
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            requests.lock().unwrap().push(String::new());
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let text = String::from_utf8(request).unwrap();
            *requests.lock().unwrap().last_mut().unwrap() = text;
            let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
            let _ = socket.write_all(answer);
        }
    });
    (port, received)
}

#[test]
fn idn_2_4c_a_request_goes_to_the_loopback_address_and_names_the_original_host() {
    let (port, received) = serve("127.0.0.1");
    let address = format!("http://localhost:{port}/certs?a=1");
    let fetched = fetched(&one_computer(several), &address);
    assert_eq!(fetched, Ok(b"{}".to_vec()));
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(received[0].starts_with("GET /certs?a=1 HTTP/1.1\r\n"));
    let host = format!("host: localhost:{port}\r\n");
    assert_eq!(received[0].matches("host: ").count(), 1);
    assert!(received[0].contains(&host), "{}", received[0]);
}

#[test]
fn idn_2_4c_no_address_that_is_not_loopback_receives_a_connection() {
    let (port, received) = serve("0.0.0.0");
    let form = FormPost::new("Basic YTpi".to_owned(), b"token=a".to_vec());
    let names = [
        ("localhost", not_loopback as Resolve),
        ("LOCALHOST", not_loopback),
        ("0.0.0.0", system),
        ("[::ffff:127.0.0.1]", system),
        ("login.test.example", several),
        ("127.0.0.2", system),
    ];
    for (host, resolve) in names {
        let transport = one_computer(resolve);
        let address = format!("http://{host}:{port}/certs");
        let refused = Err(TransportFailure::Connection);
        assert_eq!(fetched(&transport, &address), refused, "{address}");
        let posted = transport.post_form(&address, &form, FetchLimits::ISSUER);
        assert_eq!(posted.map(|_| Vec::new()), refused, "{address}");
    }
    assert_eq!(*received.lock().unwrap(), Vec::<String>::new());
    // The listener does count the connections it receives.
    let local = format!("http://localhost:{port}/certs");
    assert_eq!(fetched(&one_computer(several), &local), Ok(b"{}".to_vec()));
    assert_eq!(received.lock().unwrap().len(), 1);
}

// Covers: behavior/identity/attack-catalog.md#48
#[test]
fn idn_2_4c_the_tokens_of_an_issuer_whose_name_is_not_loopback_are_rejected() {
    #[derive(serde::Deserialize)]
    struct Document {
        identity: RawIdentitySection,
    }
    let (port, received) = serve("0.0.0.0");
    let issuer = format!("http://localhost:{port}/local");
    let document: Document = toml::from_str(&format!(
        "[identity]\nresource = \"http://localhost:8443\"\n\n[[identity.issuers]]\n\
         id = \"local\"\nissuer = \"{issuer}\"\nuser_type = \"internal\"\nlane = \"screen\"\n\
         advertise = true\nmax_scopes = [\"accipiter:query\"]\n"
    ))
    .unwrap();
    let mode = InstallationTransport::OneComputer;
    let settings =
        IdentitySettings::check_with(document.identity, Environment::Production, mode).unwrap();
    let now = UtcTimestamp::from_unix_nanoseconds(1_800_000_000_000_000_000);
    let transport = one_computer(not_loopback);
    let keys = FetchedKeySource::new(&settings, transport, TestClock::new(now), mode);
    let encoded = |text: &str| accipiter_contracts::base64::encode_url(text.as_bytes());
    let token = [
        encoded(r#"{"alg":"EdDSA","kid":"a"}"#),
        encoded(&format!(r#"{{"iss":"{issuer}"}}"#)),
        encoded("signature"),
    ]
    .join(".");
    let outcome = JwtValidator::new(settings, keys).validate(&AccessToken::new(token), None, now);
    assert_eq!(outcome.map(drop), Err(IdentityRejection::KeysUnavailable));
    assert_eq!(*received.lock().unwrap(), Vec::<String>::new());
}
