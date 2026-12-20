//! The file of the operator's authorities, `identity.tls_trust_bundle` (IDN-2.4a): a valid file
//! lets `serve` start; a missing or unreadable file, or one that holds anything but certificates
//! of authorities, stops the start with `ACC_IDN_TRUST_BUNDLE_INVALID`, and `check --connect`
//! reports it for every issuer.

use accipiter_identity::{Environment, IdentitySettings, RawIdentitySection};

use super::*;
use crate::connect::{Line, issuer_lines};

/// The line of the failure, with the fixed message of ERR-1.10.
const LINE: &str = "ACC_IDN_TRUST_BUNDLE_INVALID: The file of trusted authorities is not valid.\n";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn read_fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

/// A file `name` holding `content`, in a directory of the test.
fn bundle_file(name: &str, content: &[u8]) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("accipiter-bundle-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("bundle.pem");
    std::fs::write(&path, content).unwrap();
    path
}

/// [`UPSTREAM`] with `tls_trust_bundle` naming `path`, as a TOML literal string.
fn with_bundle(path: &Path) -> String {
    let line = format!("[identity]\ntls_trust_bundle = '{}'\n", path.display());
    UPSTREAM.replacen("[identity]\n", &line, 1)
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

/// Every path that names no bundle of authorities, by name: no file, a directory, and files
/// that hold something else.
fn invalid_files() -> Vec<(&'static str, PathBuf)> {
    let authority = String::from_utf8(read_fixture("trust-authority.pem")).unwrap();
    let unknown = authority.replace("CERTIFICATE", "TRUSTED THING");
    let contents: [(&str, Vec<u8>); 6] = [
        ("empty", Vec::new()),
        ("key", read_fixture("trust-issuer-key.pem")),
        (
            "unknown-block",
            format!("{authority}{unknown}").into_bytes(),
        ),
        (
            "not-a-certificate",
            b"-----BEGIN CERTIFICATE-----\nAAECAwQF\n-----END CERTIFICATE-----\n".to_vec(),
        ),
        ("leaf", read_fixture("trust-issuer-certificate.pem")),
        (
            "authority-and-leaf",
            [
                authority.into_bytes(),
                read_fixture("trust-issuer-certificate.pem"),
            ]
            .concat(),
        ),
    ];
    let mut files = vec![
        ("missing", fixture("no-such-bundle.pem")),
        ("directory", fixture("")),
    ];
    files.extend(
        contents
            .into_iter()
            .map(|(name, content)| (name, bundle_file(name, &content))),
    );
    files
}

#[test]
fn idn_2_4a_a_bundle_of_authorities_lets_serve_start() {
    let configuration = configuration(
        "bundle-valid",
        &with_bundle(&fixture("trust-authority.pem")),
    );
    assert_eq!(
        configuration.identity.tls_trust_bundle(),
        Some(fixture("trust-authority.pem").as_path())
    );
    assert_eq!(started(configuration), Ok(()));
}

#[test]
fn idn_2_4a_an_invalid_bundle_stops_the_start_with_its_code() {
    for (name, path) in invalid_files() {
        let configuration = configuration(&format!("bundle-{name}"), &with_bundle(&path));
        let failure = started(configuration).unwrap_err();
        assert_eq!(failure, ServeFailure::TrustBundleInvalid, "{name}");
        assert_eq!(failure.line(), LINE, "{name}");
        assert!(!failure.line().contains("bundle.pem"), "{name}");
    }
}

#[test]
fn idn_2_4a_check_connect_reports_an_invalid_bundle_for_every_issuer() {
    let path = bundle_file(
        "connect-leaf",
        &read_fixture("trust-issuer-certificate.pem"),
    );
    let text = format!(
        "resource = \"https://a.test.example\"\ntls_trust_bundle = '{}'\n\
         [[issuers]]\nid = \"office\"\nissuer = \"https://127.0.0.1:9/realms/office\"\n\
         user_type = \"internal\"\nlane = \"screen\"\nadvertise = false\n\
         max_scopes = [\"accipiter:query\"]\n",
        path.display()
    );
    let raw = toml::from_str::<RawIdentitySection>(&text).unwrap();
    let identity = IdentitySettings::check(raw, Environment::Test).unwrap();
    assert_eq!(
        issuer_lines(&identity),
        [Line {
            target: "issuer office".to_owned(),
            failure: Some("ACC_IDN_TRUST_BUNDLE_INVALID"),
        }]
    );
}
