use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier as _;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{PrivateKeyDer, ServerName, UnixTime};

use super::*;

mod one_computer;

const EVERY_TRANSPORT: [InstallationTransport; 3] = [
    InstallationTransport::Https,
    InstallationTransport::OneComputer,
    InstallationTransport::Development,
];

/// A fixture of `crates/accipiter-program/tests/fixtures/`, where the test certificates live.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../accipiter-program/tests/fixtures")
        .join(name)
}

fn certificate(name: &str) -> CertificateDer<'static> {
    CertificateDer::from_pem_file(fixture(name)).unwrap()
}

/// Serves one HTTPS exchange on the loopback interface with the certificate `certificate` and
/// the key `key`, and answers `{}`; returns the address of the keys.
fn serve_once(certificate_name: &str, key: &str) -> String {
    let key = PrivateKeyDer::from_pem_file(fixture(key)).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let configuration = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate(certificate_name)], key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let connection = rustls::ServerConnection::new(Arc::new(configuration)).unwrap();
        let mut stream = rustls::StreamOwned::new(connection, socket);
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        let response = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
        let _ = stream.write_all(response);
        let _ = stream.flush();
        stream.conn.send_close_notify();
        let _ = stream.flush();
    });
    format!("https://127.0.0.1:{port}/certs")
}

/// The body of a `GET` of `address`, or the failure.
fn fetched(transport: &HyperTransport, address: &str) -> Result<Vec<u8>, TransportFailure> {
    transport
        .get(address, FetchLimits::ISSUER)
        .map(|response| response.body().to_vec())
}

#[test]
fn idn_4_4_an_address_that_is_not_a_uri_fails_without_a_request() {
    let transport = HyperTransport::new(InstallationTransport::Https, None).unwrap();
    assert_eq!(
        transport.get("not an address", FetchLimits::ISSUER),
        Err(TransportFailure::Connection)
    );
    assert_eq!(
        format!("{transport:?}"),
        "HyperTransport { mode: Https, .. }"
    );
}

#[test]
fn idn_2_4_plain_http_is_refused_by_the_client_outside_development_mode() {
    let transport = HyperTransport::new(InstallationTransport::Https, None).unwrap();
    assert_eq!(
        transport.get("http://127.0.0.1:9/certs", FetchLimits::ISSUER),
        Err(TransportFailure::Connection)
    );
}

#[test]
fn idn_2_4a_an_issuer_certified_by_an_authority_of_the_bundle_is_reached() {
    let bundle = fixture("trust-authority.pem");
    for mode in EVERY_TRANSPORT {
        let transport = HyperTransport::new(mode, Some(&bundle)).unwrap();
        let address = serve_once("trust-issuer-certificate.pem", "trust-issuer-key.pem");
        assert_eq!(
            fetched(&transport, &address),
            Ok(b"{}".to_vec()),
            "{mode:?}"
        );
    }
}

#[test]
fn idn_2_4a_without_the_bundle_the_same_issuer_is_refused_in_every_mode() {
    for mode in EVERY_TRANSPORT {
        let transport = HyperTransport::new(mode, None).unwrap();
        let address = serve_once("trust-issuer-certificate.pem", "trust-issuer-key.pem");
        assert_eq!(
            fetched(&transport, &address),
            Err(TransportFailure::Connection),
            "{mode:?}"
        );
    }
}

#[test]
fn idn_2_4a_an_authority_constrained_to_office_example_does_not_certify_the_loopback_address() {
    let bundle = fixture("trust-office-authority.pem");
    for mode in EVERY_TRANSPORT {
        let transport = HyperTransport::new(mode, Some(&bundle)).unwrap();
        let address = serve_once(
            "trust-office-loopback-certificate.pem",
            "trust-office-loopback-key.pem",
        );
        assert_eq!(
            fetched(&transport, &address),
            Err(TransportFailure::Connection),
            "{mode:?}"
        );
    }
}

#[test]
fn idn_2_4a_an_authority_constrained_to_office_example_certifies_no_other_name() {
    let bundle = fixture("trust-office-authority.pem");
    let roots = root_store(Some(&bundle)).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
        .build()
        .unwrap();
    let verify = |name: &str, server: &str| {
        let server = ServerName::try_from(server.to_owned()).unwrap();
        verifier
            .verify_server_cert(&certificate(name), &[], &server, &[], UnixTime::now())
            .map(drop)
            .map_err(|error| format!("{error:?}"))
    };
    assert_eq!(
        verify(
            "trust-office-issuer-certificate.pem",
            "issuer.office.example"
        ),
        Ok(())
    );
    for (name, server) in [
        ("trust-other-issuer-certificate.pem", "issuer.other.example"),
        ("trust-office-loopback-certificate.pem", "127.0.0.1"),
    ] {
        let refused = verify(name, server).unwrap_err();
        assert!(refused.contains("NameConstraintViolation"), "{refused}");
    }
}

/// What [`HyperTransport::new`] answers for a bundle file holding `content`.
fn built_with(name: &str, content: &[u8]) -> Result<(), HyperTransportError> {
    let directory = std::env::temp_dir().join(format!(
        "accipiter-trust-bundle-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("bundle.pem");
    std::fs::write(&path, content).unwrap();
    let [https, one_computer, development] =
        EVERY_TRANSPORT.map(|mode| HyperTransport::new(mode, Some(&path)).map(drop));
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(one_computer, https);
    assert_eq!(development, https);
    https
}

fn read_fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

#[test]
fn idn_2_4a_a_bundle_of_several_authorities_is_accepted() {
    let mut content = read_fixture("trust-authority.pem");
    content.extend(read_fixture("trust-office-authority.pem"));
    assert_eq!(built_with("several", &content), Ok(()));
}

#[test]
fn idn_2_4a_an_invalid_bundle_is_refused_with_its_code() {
    let authority = String::from_utf8(read_fixture("trust-authority.pem")).unwrap();
    let not_a_certificate = "-----BEGIN CERTIFICATE-----\nAAECAwQF\n-----END CERTIFICATE-----\n";
    let unknown_block = authority.replace("CERTIFICATE", "TRUSTED THING");
    let cases: [(&str, Vec<u8>); 7] = [
        ("empty", Vec::new()),
        ("text", b"no certificate here\n".to_vec()),
        ("key", read_fixture("trust-issuer-key.pem")),
        (
            "unknown-block",
            format!("{authority}{unknown_block}").into_bytes(),
        ),
        ("not-a-certificate", not_a_certificate.as_bytes().to_vec()),
        ("leaf", read_fixture("trust-issuer-certificate.pem")),
        (
            "authority-and-leaf",
            [
                read_fixture("trust-authority.pem"),
                read_fixture("trust-issuer-certificate.pem"),
            ]
            .concat(),
        ),
    ];
    for (name, content) in cases {
        let error = built_with(name, &content).unwrap_err();
        assert_eq!(error, HyperTransportError::TrustBundleInvalid, "{name}");
        assert_eq!(
            error.startup_code(),
            Some(StartupCode::IdnTrustBundleInvalid),
            "{name}"
        );
    }
}

#[test]
fn idn_2_4a_a_missing_or_unreadable_bundle_is_refused_with_its_code() {
    // A directory cannot be read as a file.
    for path in [fixture("no-such-bundle.pem"), fixture("")] {
        assert_eq!(
            HyperTransport::new(InstallationTransport::Https, Some(&path)).map(drop),
            Err(HyperTransportError::TrustBundleInvalid),
            "{}",
            path.display()
        );
    }
    assert_eq!(
        HyperTransportError::RootCertificatesUnavailable.startup_code(),
        None
    );
}
