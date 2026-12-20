//! ENG-3.10 (test cases 2 and 2a of `standards.md`): no `Debug` and no `Display` of a type that
//! holds a secret, a session ticket, a key or a result value shows any of its content.
//!
//! The list holds every such type of `accipiter-ports`, and every such type the program holds:
//! the program defines none of its own, so these are the types of the crates it wires in which
//! it keeps what it reads (the receipt and ticket keys, the passwords and secrets of the data
//! stores and issuers, the tickets and receipts it passes on, and the items of a result it
//! delivers). A type without `Display` is
//! checked to have none, so that one added later joins the check.

#![cfg(test)]

use std::fmt;
use std::sync::Arc;

use accipiter_contracts::{SessionTicket, SignedReceipt};
use accipiter_core::ResultItem;
use accipiter_executor_duckdb::SecretText;
use accipiter_identity::ClientSecret;
use accipiter_ports::{
    AccessToken, ActiveModel, CatalogDocuments, DevelopmentToken, EngineDetail, ModelVersion,
    PlanDocument, ProofContext, StoredObject, TokenScheme, UtcTimestamp, Version,
};
use accipiter_receipt::ReceiptKey;
use accipiter_session::TicketKey;
use arrow::array::{RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema};

/// The Ed25519 private key of RFC 8410, section 10.3, in PKCS#8 DER.
const SIGNING_KEY: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69, 0xf8, 0xad,
    0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44, 0x75, 0x58, 0x42,
];

/// The private seed of [`SIGNING_KEY`], as each form a rendering could show it in: hexadecimal,
/// base64url, base64 and the list of its bytes.
const SEED_FORMS: [&str; 4] = [
    "d4ee72db",
    "1O5y2_kTWErVttjx92n4rTr",
    "1O5y2/kTWErVttjx92n4rTr",
    "212, 238, 114",
];

/// The content every other value of the test holds.
const CONTENT: &str = "content-secret-7f3a";

/// A value and its `Display`, when its type has one.
struct Probe<'a, T>(&'a T);

/// The `Display` of a type that has one.
trait WithDisplay {
    fn display(&self) -> Option<String>;
}

impl<T: fmt::Display> WithDisplay for &Probe<'_, T> {
    fn display(&self) -> Option<String> {
        Some(self.0.to_string())
    }
}

/// No `Display`, for a type that has none.
trait WithoutDisplay {
    fn display(&self) -> Option<String>;
}

impl<T> WithoutDisplay for Probe<'_, T> {
    fn display(&self) -> Option<String> {
        None
    }
}

/// The `Debug` of `$value`, then its `Display` if its type has one.
macro_rules! renderings {
    ($value:expr) => {{
        let value = &$value;
        let mut shown = vec![format!("{value:?}"), format!("{value:#?}")];
        shown.extend((&&Probe(value)).display());
        shown
    }};
}

fn assert_hidden(name: &str, shown: &[String], hidden: &[&str]) {
    for rendering in shown {
        for content in hidden {
            assert!(
                !rendering.contains(content),
                "{name} shows {content}: {rendering}"
            );
        }
    }
}

#[test]
fn eng_3_10_the_probe_reads_the_display_of_a_type_that_has_one() {
    let version = ModelVersion::new(&"b".repeat(64)).unwrap();
    let shown = renderings!(version);
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert_eq!(shown[2], "b".repeat(64));
}

#[test]
fn eng_3_10_an_access_token_shows_none_of_its_content() {
    let shown = renderings!(AccessToken::new(CONTENT.to_owned()));
    assert_hidden("AccessToken", &shown, &[CONTENT]);
    assert_eq!(shown.len(), 2, "an access token has no Display: {shown:?}");
}

#[test]
fn eng_3_10_every_port_type_that_holds_a_secret_or_a_result_value_shows_none_of_it() {
    let proof = ProofContext::new(
        TokenScheme::Dpop,
        vec![CONTENT.to_owned()],
        "GET".to_owned(),
        "https://accipiter.example/v1/models".to_owned(),
    );
    assert_hidden("ProofContext", &renderings!(proof), &[CONTENT]);
    let token = DevelopmentToken {
        access_token: AccessToken::new(CONTENT.to_owned()),
        expires_in_seconds: 300,
    };
    assert_hidden("DevelopmentToken", &renderings!(token), &[CONTENT]);
    let detail = EngineDetail::new(CONTENT.to_owned());
    assert_hidden("EngineDetail", &renderings!(detail), &[CONTENT]);
    let plan = PlanDocument::new(CONTENT.as_bytes().to_vec());
    assert_hidden("PlanDocument", &renderings!(plan), &[CONTENT]);
    let object = StoredObject {
        bytes: CONTENT.as_bytes().to_vec(),
        version: Version::new(None, None),
    };
    assert_hidden("StoredObject", &renderings!(object), &[CONTENT]);
    let catalog = CatalogDocuments::new(CONTENT.as_bytes().to_vec(), CONTENT.as_bytes().to_vec());
    assert_hidden("CatalogDocuments", &renderings!(catalog), &[CONTENT]);
    let model = ActiveModel::new(
        ModelVersion::new(&"a".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CONTENT.as_bytes().to_vec(),
    );
    assert_hidden("ActiveModel", &renderings!(model), &[CONTENT]);
}

#[test]
fn eng_3_10_the_tickets_and_receipts_the_program_passes_on_show_none_of_their_content() {
    let ticket = SessionTicket::try_from(CONTENT.to_owned()).unwrap();
    assert_hidden("SessionTicket", &renderings!(ticket), &[CONTENT]);
    let receipt = SignedReceipt::try_from(CONTENT.to_owned()).unwrap();
    assert_hidden("SignedReceipt", &renderings!(receipt), &[CONTENT]);
}

#[test]
fn eng_3_10_the_keys_and_secrets_the_program_holds_show_none_of_their_content() {
    let receipt_key = ReceiptKey::from_pkcs8(&SIGNING_KEY).unwrap();
    assert_hidden("ReceiptKey", &renderings!(receipt_key), &SEED_FORMS);
    let ticket_key = TicketKey::from_pkcs8(&SIGNING_KEY).unwrap();
    assert_hidden("TicketKey", &renderings!(ticket_key), &SEED_FORMS);
    let secret = SecretText::new(CONTENT.to_owned());
    assert_hidden("SecretText", &renderings!(secret), &[CONTENT]);
    let client_secret = ClientSecret::new(CONTENT.to_owned());
    assert_hidden("ClientSecret", &renderings!(client_secret), &[CONTENT]);
}

#[test]
fn eng_3_10_a_result_item_shows_neither_its_values_nor_its_receipt() {
    let schema = Schema::new(vec![Field::new("zone", DataType::Utf8, false)]);
    let values = StringArray::from(vec![CONTENT, CONTENT]);
    let batch = RecordBatch::try_new(Arc::new(schema), vec![Arc::new(values)]).unwrap();
    let shown = renderings!(ResultItem::Batch(batch));
    assert_hidden("ResultItem::Batch", &shown, &[CONTENT]);
    assert!(shown[0].contains("2 rows"), "{shown:?}");
    let receipt = SignedReceipt::try_from(CONTENT.to_owned()).unwrap();
    assert_hidden(
        "ResultItem::Receipt",
        &renderings!(ResultItem::Receipt(receipt)),
        &[CONTENT],
    );
}
