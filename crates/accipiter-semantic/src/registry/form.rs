//! The form of every object of the registry, checked from its key and its bytes alone (ADM-10.9).

use accipiter_ports::{ModelVersion, ObjectForm, ObjectKey};

use super::layout;
use super::records::{PointerRecord, ProposalRecord, RegistrationRecord, decode};

/// The form of the object of the durable place at `key` with the content `bytes`. The form of a
/// model is Menura's, which checked it against its catalog when it was registered (ADM-3.1): its
/// copy is only checked to be a text that is not empty.
#[must_use]
pub fn model_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let Some(name) = key.as_str().strip_prefix("models/") else {
        return ObjectForm::Undefined;
    };
    if name == "active" {
        return ObjectForm::of(is_pointer(bytes));
    }
    let Some((version, object)) = name
        .strip_prefix("versions/")
        .and_then(|rest| rest.split_once('/'))
    else {
        return ObjectForm::Invalid;
    };
    let readable = match object {
        layout::MODEL => std::str::from_utf8(bytes).is_ok_and(|model| !model.is_empty()),
        layout::REGISTRATION => decode::<RegistrationRecord>(bytes).is_ok(),
        layout::PROPOSAL => decode::<ProposalRecord>(bytes).is_ok(),
        _ => false,
    };
    ObjectForm::of(readable && ModelVersion::new(version).is_some())
}

/// Whether `bytes` are the pointer, with a version in every activation (ADM-3.5).
fn is_pointer(bytes: &[u8]) -> bool {
    decode::<PointerRecord>(bytes).is_ok_and(|pointer| {
        let mut activations = pointer.activations.iter();
        activations.all(|activation| activation.version().is_ok())
    })
}
