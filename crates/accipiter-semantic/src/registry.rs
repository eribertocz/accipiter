//! The model registry and the active-model pointer over the durable place (ADM-3, OPS-2).
//!
//! The objects and their keys are described in [`layout`]. The pointer holds the whole history
//! of activations, so one conditional write of one object activates a version (ADM-3.5,
//! OPS-2.3): the status and the activations of every entry, and which proposals still stand,
//! are derived from it.

mod active;
mod entries;
mod form;
mod layout;
mod reading;
mod records;

use std::sync::Arc;

use accipiter_ports::{
    ActiveModel, ActiveModelState, Administrator, Clock, ConditionalWrite, ModelEntry,
    ModelRegistry, ModelRegistryError, ModelVersion, ModelVersions, ObjectKey, ObjectStore,
    PortFuture, PublicationState, Registration, Version,
};

use crate::validation::{ModelRejected, validate_model};
use crate::version::model_version;
use active::ActiveCache;
use entries::proposal_stands;
use records::{
    ActivationRecord, PointerRecord, ProposalRecord, RegistrationRecord, StoredAdministrator,
    encode,
};

pub use active::REREAD_INTERVAL;
pub use form::model_form;

/// Whether activating a version requires the approval of a second administrator
/// (`models.require_second_approver`, ADM-3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondApprover {
    /// Activation requires an approval by an identity other than the proposer.
    Required,
    /// Proposing and approving are allowed and not required (the default).
    NotRequired,
}

/// The model registry of ADM-3 over an [`ObjectStore`]: the durable place (OPS-2).
pub struct DurableModelRegistry<S> {
    store: S,
    clock: Arc<dyn Clock>,
    second_approver: SecondApprover,
    active: ActiveCache,
}

impl<S: ObjectStore> DurableModelRegistry<S> {
    /// The registry kept in `store`, timed by `clock`, with the approval rule `second_approver`.
    #[must_use]
    pub fn new(store: S, clock: Arc<dyn Clock>, second_approver: SecondApprover) -> Self {
        Self {
            store,
            clock,
            second_approver,
            active: ActiveCache::default(),
        }
    }

    async fn register_version(
        &self,
        model: Vec<u8>,
        label: Option<String>,
        publication: &PublicationState,
        by: &Administrator,
    ) -> Result<Registration, ModelRegistryError> {
        let catalog = publication
            .require()
            .map_err(|_| ModelRegistryError::NoDataPublication)?
            .catalog();
        let version = model_version(&model, catalog.schema())?;
        self.store.create(&layout::model(&version)?, model).await?;
        let record = RegistrationRecord {
            label,
            registered_at: self.clock.now_utc().unix_nanoseconds(),
            registered_by: StoredAdministrator::of(by),
        };
        let written = self
            .store
            .create(&layout::registration(&version)?, encode(&record)?)
            .await?;
        let (pointer, _) = reading::pointer(&self.store).await?;
        let entry = reading::entry_under(&self.store, &version, &pointer).await?;
        Ok(match written {
            ConditionalWrite::Written(_) => Registration::Created(entry),
            ConditionalWrite::Rejected => Registration::AlreadyRegistered(entry),
        })
    }

    async fn list_entries(&self) -> Result<Vec<ModelEntry>, ModelRegistryError> {
        let (pointer, _) = reading::pointer(&self.store).await?;
        let listed = self.store.list(Some(&layout::versions()?)).await?;
        let mut entries = Vec::new();
        for version in listed
            .iter()
            .filter_map(|object| layout::registered_version(&object.key))
        {
            entries.push(reading::entry_under(&self.store, &version, &pointer).await?);
        }
        entries.sort_by(|first, second| {
            second
                .registered_at
                .cmp(&first.registered_at)
                .then_with(|| first.version.cmp(&second.version))
        });
        Ok(entries)
    }

    async fn read_entry(&self, version: &ModelVersion) -> Result<ModelEntry, ModelRegistryError> {
        let (pointer, _) = reading::pointer(&self.store).await?;
        reading::entry_under(&self.store, version, &pointer).await
    }

    async fn record_proposal(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        reading::registration(&self.store, version).await?;
        let (pointer, _) = reading::pointer(&self.store).await?;
        let earlier = reading::proposal(&self.store, version).await?;
        let record = ProposalRecord {
            activation_count: pointer.activations.len(),
            proposed_by: StoredAdministrator::of(by),
            approved_by: None,
        };
        let expected = earlier.map(|(_, stored)| stored);
        self.write(
            &layout::proposal(version)?,
            encode(&record)?,
            expected.as_ref(),
        )
        .await?;
        reading::entry_under(&self.store, version, &pointer).await
    }

    async fn record_approval(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        reading::registration(&self.store, version).await?;
        let (pointer, _) = reading::pointer(&self.store).await?;
        let (mut proposal, stored) = reading::proposal(&self.store, version)
            .await?
            .filter(|(proposal, _)| proposal_stands(version, proposal, &pointer))
            .ok_or(ModelRegistryError::NotProposed)?;
        if proposal.proposed_by.administrator()? == *by {
            return Err(ModelRegistryError::SecondApproverRequired);
        }
        proposal.approved_by = Some(StoredAdministrator::of(by));
        self.write(
            &layout::proposal(version)?,
            encode(&proposal)?,
            Some(&stored),
        )
        .await?;
        reading::entry_under(&self.store, version, &pointer).await
    }

    async fn activate_version(
        &self,
        version: &ModelVersion,
        publication: &PublicationState,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        reading::registration(&self.store, version).await?;
        let (mut pointer, stored) = reading::pointer(&self.store).await?;
        if pointer
            .current()
            .is_some_and(|current| current.version == version.as_str())
        {
            return reading::entry_under(&self.store, version, &pointer).await;
        }
        let catalog = publication
            .require()
            .map_err(|_| ModelRegistryError::NoDataPublication)?
            .catalog();
        let content = reading::model(&self.store, version).await?;
        validate_model(&content, catalog).map_err(|rejected| match rejected {
            ModelRejected::NotLoaded(diagnostics) | ModelRejected::InvalidState(diagnostics) => {
                ModelRegistryError::Incompatible(diagnostics)
            }
        })?;
        self.require_approval(version, &pointer).await?;
        let activated_at = self.clock.now_utc();
        pointer.activations.push(ActivationRecord {
            version: version.as_str().to_owned(),
            activated_at: activated_at.unix_nanoseconds(),
            activated_by: StoredAdministrator::of(by),
        });
        self.write(&layout::pointer()?, encode(&pointer)?, stored.as_ref())
            .await?;
        let model = ActiveModel::new(version.clone(), activated_at, content)
            .with_previous(pointer.previous()?);
        self.active
            .keep(self.clock.as_ref(), ActiveModelState::Active(model));
        reading::entry_under(&self.store, version, &pointer).await
    }

    /// Checks the approval `models.require_second_approver` requires (ADM-3.4).
    async fn require_approval(
        &self,
        version: &ModelVersion,
        pointer: &PointerRecord,
    ) -> Result<(), ModelRegistryError> {
        if self.second_approver == SecondApprover::NotRequired {
            return Ok(());
        }
        let approved =
            reading::proposal(&self.store, version)
                .await?
                .is_some_and(|(proposal, _)| {
                    proposal.approved_by.is_some() && proposal_stands(version, &proposal, pointer)
                });
        if approved {
            Ok(())
        } else {
            Err(ModelRegistryError::SecondApproverRequired)
        }
    }

    async fn read_active(&self) -> Result<ActiveModelState, ModelRegistryError> {
        if let Some(state) = self.active.fresh(self.clock.as_ref()) {
            return Ok(state);
        }
        let (pointer, _) = reading::pointer(&self.store).await?;
        let state = match pointer.current() {
            None => ActiveModelState::None,
            Some(current) => {
                let version = current.version()?;
                let content = reading::model(&self.store, &version).await?;
                let model = ActiveModel::new(version, current.activated_at(), content);
                ActiveModelState::Active(model.with_previous(pointer.previous()?))
            }
        };
        self.active.keep(self.clock.as_ref(), state.clone());
        Ok(state)
    }

    /// The registered copy of `version`, whatever its status (SES-6.7).
    async fn read_version(&self, version: &ModelVersion) -> Result<Vec<u8>, ModelRegistryError> {
        reading::registration(&self.store, version).await?;
        reading::model(&self.store, version).await
    }

    /// Writes `bytes` at `key` "only if absent" when `expected` is `None`, "only if unchanged"
    /// otherwise (OPS-2.3).
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::ActivationConflict`] when the condition did not hold.
    async fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: Option<&Version>,
    ) -> Result<(), ModelRegistryError> {
        let written = match expected {
            None => self.store.create(key, bytes).await?,
            Some(expected) => self.store.update(key, bytes, expected).await?,
        };
        match written {
            ConditionalWrite::Written(_) => Ok(()),
            ConditionalWrite::Rejected => Err(ModelRegistryError::ActivationConflict),
        }
    }
}

impl<S: ObjectStore> ModelRegistry for DurableModelRegistry<S> {
    async fn register(
        &self,
        model: Vec<u8>,
        label: Option<String>,
        publication: &PublicationState,
        by: &Administrator,
    ) -> Result<Registration, ModelRegistryError> {
        self.register_version(model, label, publication, by).await
    }

    async fn list(&self, _by: &Administrator) -> Result<Vec<ModelEntry>, ModelRegistryError> {
        self.list_entries().await
    }

    async fn entry(
        &self,
        version: &ModelVersion,
        _by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        self.read_entry(version).await
    }

    async fn propose(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        self.record_proposal(version, by).await
    }

    async fn approve(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        self.record_approval(version, by).await
    }

    async fn activate(
        &self,
        version: &ModelVersion,
        publication: &PublicationState,
        by: &Administrator,
    ) -> Result<ModelEntry, ModelRegistryError> {
        self.activate_version(version, publication, by).await
    }

    async fn active(&self) -> Result<ActiveModelState, ModelRegistryError> {
        self.read_active().await
    }
}

/// Every registered version stays readable: nothing is ever deleted (SES-6.7, ADM-3.9).
impl<S: ObjectStore> ModelVersions for DurableModelRegistry<S> {
    fn model_content<'a>(
        &'a self,
        version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(self.read_version(version))
    }
}
