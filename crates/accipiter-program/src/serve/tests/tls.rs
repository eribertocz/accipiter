//! `serve` in direct mode (API-2.1, API-2.2, OPS-4.1, OPS-4.1a): the certificate chain is read
//! from the file `tls.certificate` and the private key from the secret `tls.private_key`; the
//! door then offers TLS 1.3 only, with HTTP/2 and HTTP/1.1, and refuses an unencrypted
//! connection. Each start-up failure prints its fixed line, naming no path and no content.

use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, ProtocolVersion, RootCertStore, StreamOwned};

use super::*;
use crate::configuration::{DeclaredDoor, DoorDeclaration, TlsDeclaration};

/// The invented certificate of the tests, for `accipiter.test.example` and `127.0.0.1`.
const CERTIFICATE: &[u8] = include_bytes!("../../../tests/fixtures/tls-certificate.pem");

/// The invented private key of [`CERTIFICATE`], PKCS#8 PEM.
const PRIVATE_KEY: &str = include_str!("../../../tests/fixtures/tls-key.pem");

/// The secret of the key in [`DIRECT`].
const KEY_SECRET: &str = "accipiter_tls_key";

const DIRECT: &str = "environment = \"test\"\n[identity]\nresource = \"https://a.test.example\"\n\
                      [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n\
                      [doors.api.tls]\nmode = \"direct\"\ncertificate = \"tls/cert.pem\"\n\
                      private_key = \"secret:accipiter_tls_key\"\n";

/// The failure line of an unusable certificate (API-2.2).
const CERTIFICATE_LINE: &str = "ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls\n";

/// A configuration in direct mode whose key secret holds `key`, and whose certificate file,
/// outside the secrets directory, holds `certificate`; without it, the file does not exist.
fn direct(name: &str, key: &str, certificate: Option<&[u8]>) -> Configuration {
    let mut configuration = configuration(name, DIRECT);
    let secrets = configuration.secrets_directory.clone().unwrap();
    let key_file = secrets.join(KEY_SECRET);
    std::fs::write(&key_file, key).unwrap();
    restrict(&key_file, 0o600);
    let file = secrets.parent().unwrap().join("certificate.pem");
    if let Some(certificate) = certificate {
        std::fs::write(&file, certificate).unwrap();
    }
    let DoorDeclaration::On(door) = &mut configuration.door else {
        panic!("the door is on")
    };
    let DeclaredDoor {
        tls: TlsDeclaration::Direct { certificate, .. },
        ..
    } = door.as_mut()
    else {
        panic!("the door is on, in direct mode")
    };
    *certificate = file;
    configuration
}

/// What `start_serving` answers for `configuration`; the door is dropped at once.
fn started(configuration: Configuration) -> Result<(), ServeFailure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let worker = PathBuf::from("accipiter-worker");
        start_serving(configuration, Arc::new(Publications::new()), None, worker)
            .await
            .map(drop)
    })
}

/// A TLS connection to `address` that trusts the test certificate only, offering `versions`
/// and the protocols `protocols`, with its handshake complete.
fn connect(
    address: SocketAddr,
    versions: &[&'static rustls::SupportedProtocolVersion],
    protocols: &[&[u8]],
) -> std::io::Result<StreamOwned<ClientConnection, TcpStream>> {
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CERTIFICATE) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = protocols.iter().map(|protocol| protocol.to_vec()).collect();
    let name = ServerName::try_from("accipiter.test.example").unwrap();
    let connection = ClientConnection::new(Arc::new(config), name).unwrap();
    let mut stream = StreamOwned::new(connection, TcpStream::connect(address)?);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    Ok(stream)
}

#[test]
fn api_2_2_direct_mode_serves_tls_1_3_with_http_2_and_http_1_1() {
    let running = launch(direct("tls-direct", PRIVATE_KEY, Some(CERTIFICATE)));
    let address = running.address.unwrap();
    let versions = [&rustls::version::TLS13];
    let http2 = connect(address, &versions, &[b"h2", b"http/1.1"]).unwrap();
    assert_eq!(
        http2.conn.protocol_version(),
        Some(ProtocolVersion::TLSv1_3)
    );
    assert_eq!(http2.conn.alpn_protocol(), Some(&b"h2"[..]));
    let mut http1 = connect(address, &versions, &[b"http/1.1"]).unwrap();
    assert_eq!(http1.conn.alpn_protocol(), Some(&b"http/1.1"[..]));
    http1
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = Vec::new();
    let _ = http1.read_to_end(&mut response);
    let response = String::from_utf8_lossy(&response);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    running.stop();
}

#[test]
fn api_2_2_an_unencrypted_connection_in_direct_mode_is_refused() {
    let running = launch(direct("tls-plain", PRIVATE_KEY, Some(CERTIFICATE)));
    let address = running.address.unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let _ = stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    assert!(!response.starts_with(b"HTTP/"), "{response:?}");
    running.stop();
}

#[test]
fn api_2_2_a_tls_1_2_connection_in_direct_mode_is_refused() {
    let running = launch(direct("tls-12", PRIVATE_KEY, Some(CERTIFICATE)));
    let address = running.address.unwrap();
    assert!(connect(address, &[&rustls::version::TLS12], &[b"http/1.1"]).is_err());
    running.stop();
}

#[test]
fn api_2_2_an_unusable_certificate_stops_the_start_naming_no_path_or_content() {
    let only_key = PRIVATE_KEY.as_bytes();
    for (name, certificate) in [
        ("tls-missing", None),
        ("tls-no-certificate", Some(only_key)),
        ("tls-not-pem", Some(&b"not a certificate"[..])),
    ] {
        let failure = started(direct(name, PRIVATE_KEY, certificate)).unwrap_err();
        assert_eq!(failure, ServeFailure::TlsCertificate, "{name}");
        assert_eq!(failure.line(), CERTIFICATE_LINE);
    }
}

#[test]
fn api_2_2_a_key_that_does_not_match_the_certificate_stops_the_start() {
    let failure = started(direct("tls-mismatch", RECEIPT_KEY, Some(CERTIFICATE))).unwrap_err();
    assert_eq!(failure, ServeFailure::TlsCertificate);
    let line = failure.line();
    assert_eq!(line, CERTIFICATE_LINE);
    assert!(!line.contains("certificate.pem") && !line.contains("MC4C"));
}

#[test]
fn ops_4_1a_a_tls_key_that_is_not_one_pem_private_key_stops_the_start() {
    let two = format!("{PRIVATE_KEY}{PRIVATE_KEY}");
    let public = PRIVATE_KEY.replace("PRIVATE KEY", "PUBLIC KEY");
    for (name, key) in [
        ("tls-key-two", two.as_str()),
        ("tls-key-public", public.as_str()),
        ("tls-key-text", "not a key\n"),
    ] {
        let failure = started(direct(name, key, Some(CERTIFICATE))).unwrap_err();
        assert_eq!(failure, ServeFailure::SecretInvalid, "{name}");
        let line = failure.line();
        assert_eq!(
            line,
            "ACC_OPS_SECRET_INVALID: A secret does not have the form its use requires.\n"
        );
        assert!(!line.contains(KEY_SECRET));
    }
}

#[test]
fn ops_4_1a_a_missing_tls_key_secret_stops_the_start() {
    let configuration = direct("tls-key-missing", PRIVATE_KEY, Some(CERTIFICATE));
    let secrets = configuration.secrets_directory.clone().unwrap();
    std::fs::remove_file(secrets.join(KEY_SECRET)).unwrap();
    assert_eq!(started(configuration), Err(ServeFailure::SecretInvalid));
}

#[cfg(unix)]
#[test]
fn ops_4_1a_a_tls_key_readable_by_other_users_stops_the_start() {
    let configuration = direct("tls-key-open", PRIVATE_KEY, Some(CERTIFICATE));
    let secrets = configuration.secrets_directory.clone().unwrap();
    restrict(&secrets.join(KEY_SECRET), 0o644);
    assert_eq!(
        started(configuration),
        Err(ServeFailure::SecretsPermissions)
    );
}
