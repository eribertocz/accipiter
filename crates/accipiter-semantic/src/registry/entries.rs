//! The entry of a version (ADM-3.3), built from its registration, its proposal and the history
//! of the pointer.

use accipiter_ports::{
    Activation, ModelEntry, ModelRegistryError, ModelStatus, ModelVersion, UtcTimestamp,
};

use super::records::{
    ActivationRecord, PointerRecord, ProposalRecord, RegistrationRecord, StoredAdministrator,
};

/// Whether `proposal` of `version` still stands under `pointer`: activating a version clears
/// the proposal and the approval of every other version, and that version keeps its own
/// (ADM-3.4, decision 0082).
pub(crate) fn proposal_stands(
    version: &ModelVersion,
    proposal: &ProposalRecord,
    pointer: &PointerRecord,
) -> bool {
    let count = pointer.activations.len();
    if proposal.activation_count == count {
        return true;
    }
    let active = pointer
        .current()
        .is_some_and(|current| current.version == version.as_str());
    active && proposal.activation_count + 1 == count
}

/// The activations of `version`, oldest first, each closed by the next activation of any
/// version.
fn activations(
    version: &ModelVersion,
    pointer: &PointerRecord,
) -> Result<Vec<Activation>, ModelRegistryError> {
    let records = &pointer.activations;
    records
        .iter()
        .enumerate()
        .filter(|(_, record)| record.version == version.as_str())
        .map(|(index, record)| {
            Ok(Activation {
                activated_at: record.activated_at(),
                activated_by: record.activated_by.administrator()?,
                deactivated_at: records.get(index + 1).map(ActivationRecord::activated_at),
            })
        })
        .collect()
}

/// The entry of `version` (ADM-3.3).
pub(crate) fn entry(
    version: &ModelVersion,
    registration: &RegistrationRecord,
    proposal: Option<&ProposalRecord>,
    pointer: &PointerRecord,
) -> Result<ModelEntry, ModelRegistryError> {
    let activations = activations(version, pointer)?;
    let active = pointer
        .current()
        .is_some_and(|current| current.version == version.as_str());
    let status = if active {
        ModelStatus::Active
    } else if activations.is_empty() {
        ModelStatus::Registered
    } else {
        ModelStatus::Previous
    };
    let standing = proposal.filter(|proposal| proposal_stands(version, proposal, pointer));
    Ok(ModelEntry {
        version: version.clone(),
        label: registration.label.clone(),
        registered_at: UtcTimestamp::from_unix_nanoseconds(registration.registered_at),
        registered_by: registration.registered_by.administrator()?,
        status,
        proposed_by: standing
            .map(|proposal| proposal.proposed_by.administrator())
            .transpose()?,
        approved_by: standing
            .and_then(|proposal| proposal.approved_by.as_ref())
            .map(StoredAdministrator::administrator)
            .transpose()?,
        activations,
    })
}
