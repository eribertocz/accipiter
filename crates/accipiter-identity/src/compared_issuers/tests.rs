use super::*;
use crate::RawIdentitySection;

fn issuer(id: &str, scopes: &[&str]) -> ComparedIssuer {
    ComparedIssuer {
        id: id.to_owned(),
        issuer: format!("https://{id}.example"),
        user_type: "internal".to_owned(),
        lane: "screen".to_owned(),
        jwks_uri: None,
        max_scopes: scopes.iter().map(|&scope| scope.to_owned()).collect(),
        machine_clients: BTreeSet::new(),
        agent_clients: BTreeSet::new(),
        allow_external_machines: false,
        tls_trust_bundle: None,
    }
}

#[test]
fn aud_3_6_test_case_4b_an_added_scope_is_a_change_of_max_scopes() {
    let before = ComparedIssuers::from_issuers(vec![issuer("corp", &["accipiter:query"])]);
    let after = ComparedIssuers::from_issuers(vec![issuer(
        "corp",
        &["accipiter:query", "accipiter:operate"],
    )]);
    assert_eq!(
        after.changes(&before),
        vec![IssuerChange {
            issuer_id: "corp".to_owned(),
            change: IssuerChangeKind::Changed,
            fields: vec!["max_scopes"],
            scopes: Some(ScopeChanges {
                added: vec!["accipiter:operate".to_owned()],
                removed: Vec::new(),
            }),
        }]
    );
    assert_ne!(after.hash(), before.hash());
}

#[test]
fn aud_3_6_test_case_4d_the_same_issuers_have_no_change_and_the_same_hash() {
    let issuers = ComparedIssuers::from_issuers(vec![issuer("b", &[]), issuer("a", &[])]);
    let again = ComparedIssuers::from_issuers(vec![issuer("a", &[]), issuer("b", &[])]);
    assert_eq!(again.changes(&issuers), Vec::new());
    assert_eq!(again.hash(), issuers.hash());
}

#[test]
fn aud_3_6_changes_are_sorted_by_issuer_id_with_added_and_removed() {
    let before = ComparedIssuers::from_issuers(vec![issuer("b", &[]), issuer("c", &[])]);
    let mut moved = issuer("c", &[]);
    moved.jwks_uri = Some("https://c.example/keys".to_owned());
    moved.tls_trust_bundle = Some("sha256:00".to_owned());
    let after = ComparedIssuers::from_issuers(vec![moved, issuer("a", &[])]);
    let changes = after.changes(&before);
    let summary: Vec<(&str, IssuerChangeKind, &[&str])> = changes
        .iter()
        .map(|change| {
            (
                change.issuer_id.as_str(),
                change.change,
                change.fields.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("a", IssuerChangeKind::Added, &[][..]),
            ("b", IssuerChangeKind::Removed, &[][..]),
            (
                "c",
                IssuerChangeKind::Changed,
                &["jwks_uri", "tls_trust_bundle"][..]
            ),
        ]
    );
    assert!(changes.iter().all(|change| change.scopes.is_none()));
}

#[test]
fn aud_3_6_a_first_start_records_every_issuer_as_added() {
    let after = ComparedIssuers::from_issuers(vec![issuer("corp", &[]), issuer("dev", &[])]);
    let changes = after.changes(&ComparedIssuers::default());
    assert_eq!(changes.len(), 2);
    assert!(
        changes
            .iter()
            .all(|change| change.change == IssuerChangeKind::Added)
    );
}

#[test]
fn aud_3_6_the_trust_bundle_is_compared_by_its_hash_only() {
    let directory = std::env::temp_dir().join(format!("aud-3-6-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let bundle = directory.join("bundle.pem");
    std::fs::write(&bundle, "-----BEGIN CERTIFICATE-----\n").unwrap();
    let raw: RawIdentitySection = toml::from_str(&format!(
        "resource = \"https://a.example\"\ntls_trust_bundle = {bundle:?}\n\
         [[issuers]]\nid = \"corp\"\nissuer = \"https://corp.example\"\n\
         user_type = \"internal\"\nlane = \"screen\"\nadvertise = true\nmax_scopes = [\"accipiter:query\"]\n"
    ))
    .unwrap();
    let settings = IdentitySettings::from_raw(raw).unwrap();
    let compared = ComparedIssuers::of(&settings).unwrap();
    let hash = compared.issuers()[0].tls_trust_bundle.clone().unwrap();
    assert!(hash.starts_with("sha256:") && hash.len() == 71);
    let text = serde_json::to_string(&compared).unwrap();
    assert!(!text.contains("BEGIN CERTIFICATE"));
    std::fs::remove_file(&bundle).unwrap();
    assert_eq!(ComparedIssuers::of(&settings), Err(TrustBundleUnreadable));
}

#[test]
fn aud_3_6_agent_clients_is_compared_and_its_absence_reads_as_before() {
    let before = ComparedIssuers::from_issuers(vec![issuer("corp", &[])]);
    let written = serde_json::to_string(&before).unwrap();
    assert!(!written.contains("agent_clients"));
    assert_eq!(
        serde_json::from_str::<ComparedIssuers>(&written).unwrap(),
        before
    );
    let mut with_assistant = issuer("corp", &[]);
    with_assistant.agent_clients = BTreeSet::from(["company-assistant".to_owned()]);
    let after = ComparedIssuers::from_issuers(vec![with_assistant]);
    assert_eq!(after.changes(&before)[0].fields, ["agent_clients"]);
    assert_ne!(after.hash(), before.hash());
}
