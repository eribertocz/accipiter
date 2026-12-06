//! The validation of a model against the catalog state in Menura's strict mode (SES-6.3), with the
//! models and catalog documents of Menura's conformance suite at the commit of TEC-3 (TST-3.5),
//! fetched by `just upstream` into `target/upstream/menura/<commit>/`. Without them the tests skip
//! with one line, or fail when `CI` is set.

#![cfg(test)]

use std::path::PathBuf;

use accipiter_ports::CatalogDocuments;
use accipiter_semantic::{ModelRejected, validate_model};

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";

/// The model and the catalog documents of one conformance model of Menura, or `None` when the
/// upstream data is absent outside CI.
fn conformance_model(name: &str) -> Option<(Vec<u8>, CatalogDocuments)> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models")
        .join(name);
    if !directory.is_dir() {
        assert!(
            std::env::var_os("CI").is_none(),
            "the Menura conformance models are absent: run `just upstream`"
        );
        println!("skip: the Menura conformance models are absent; run `just upstream`");
        return None;
    }
    let read = |file: &str| std::fs::read(directory.join(file)).unwrap();
    let catalog = CatalogDocuments::new(read("catalog-schema.json"), read("catalog-state.json"));
    Some((read("model.yaml"), catalog))
}

#[test]
fn ses_6_3_a_model_valid_against_the_state_passes() {
    let Some((model, catalog)) = conformance_model("cat-state-valid-001") else {
        return;
    };
    assert_eq!(validate_model(&model, &catalog), Ok(()));
}

#[test]
fn ses_6_3_a_state_that_breaks_the_model_fails_in_strict_mode() {
    for (name, code) in [
        ("cat-state-other-schema-001", "WCAT-04"),
        ("cat-state-unknown-source-001", "WCAT-03"),
        ("cat-state-not-json-001", "WCAT-01"),
    ] {
        let Some((model, catalog)) = conformance_model(name) else {
            return;
        };
        let Err(ModelRejected::InvalidState(diagnostics)) = validate_model(&model, &catalog) else {
            panic!("{name}: the state is rejected");
        };
        let codes: Vec<&str> = diagnostics
            .iter()
            .map(|found| found.code.as_str())
            .collect();
        assert_eq!(codes, [code], "{name}");
        assert!(
            diagnostics.iter().all(|found| !found.message.is_empty()),
            "{name}"
        );
    }
}

#[test]
fn ses_6_3_a_model_that_does_not_load_fails() {
    let Some((_, catalog)) = conformance_model("cat-state-valid-001") else {
        return;
    };
    let rejected = validate_model(b"version: \"0.1.1\"", &catalog).unwrap_err();
    assert!(
        matches!(&rejected, ModelRejected::NotLoaded(codes) if !codes.is_empty()),
        "{rejected:?}"
    );
}
