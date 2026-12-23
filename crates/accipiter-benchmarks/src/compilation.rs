//! The time of `compile` over the generated model: when each request loads the model, as every
//! request did before the loaded models were kept, and when it finds the model loaded.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, Clock, CompileFailure, CompileRequest,
    CompiledPlan, Compiler, Identity, IssuerId, Lane, ManifestId, ModelVersion, Subject, UserType,
    UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::Value;

use crate::documents;
use crate::shape::Shape;

/// The simultaneous requests of [`Workload::together`].
pub const SIMULTANEOUS: usize = 64;

/// What every measured request reads.
pub struct Workload {
    pub(crate) model: ActiveModel,
    pub(crate) publication: AdoptedPublication,
    question: RequestForm,
    pub(crate) identity: Identity,
}

impl Workload {
    /// The workload over the model of `shape`; `None` if one of its fixed identifiers is not
    /// admitted.
    #[must_use]
    pub fn of(shape: &Shape) -> Option<Self> {
        let epoch = UtcTimestamp::from_unix_nanoseconds(0);
        let Value::Object(question) = documents::question(shape) else {
            return None;
        };
        let version = ModelVersion::new(&"a".repeat(64))?;
        let manifest = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736")?;
        let catalog = CatalogDocuments::new(documents::catalog_schema(shape), b"{}".to_vec());
        Some(Self {
            model: ActiveModel::new(version, epoch, documents::model(shape)),
            publication: AdoptedPublication::new(manifest, epoch, catalog),
            question: RequestForm::Query(question),
            identity: Identity {
                issuer_id: IssuerId::new("benchmarks".to_owned()).ok()?,
                subject: Subject::new("analyst".to_owned()).ok()?,
                user_type: UserType::Internal,
                lane: Lane::new("screen".to_owned()),
                scopes: BTreeSet::new(),
                roles: BTreeSet::from(["analyst".to_owned()]),
                attributes: BTreeMap::new(),
                actor: None,
                token_id: None,
                expires_at: epoch,
            },
        })
    }

    /// The plan `compiler` gives for the question of the workload.
    ///
    /// # Errors
    ///
    /// The [`CompileFailure`] of the compiler.
    pub fn compile(&self, compiler: &SemanticCompiler) -> Result<CompiledPlan, CompileFailure> {
        compiler.compile(&CompileRequest {
            model: &self.model,
            publication: &self.publication,
            question: &self.question,
            time_zone: "UTC",
            reference_time: "2026-11-15T12:00:00Z",
            identity: &self.identity,
        })
    }

    /// The time of each of `count` requests, one after the other: with a compiler of its own,
    /// which loads the model, or, with `kept`, with one that already loaded it.
    ///
    /// # Errors
    ///
    /// The [`CompileFailure`] of the first request that fails.
    pub fn alone(
        &self,
        clock: &dyn Clock,
        count: usize,
        kept: bool,
    ) -> Result<Vec<Duration>, CompileFailure> {
        let shared = SemanticCompiler::new();
        if kept {
            self.compile(&shared)?;
        }
        (0..count)
            .map(|_| {
                let own = SemanticCompiler::new();
                let started = clock.now_monotonic();
                self.compile(if kept { &shared } else { &own })?;
                Ok(clock.now_monotonic().duration_since(started))
            })
            .collect()
    }

    /// The time until the last of [`SIMULTANEOUS`] requests that arrive at once has its plan,
    /// just after an activation: with a compiler each, or, with `kept`, sharing one.
    ///
    /// # Errors
    ///
    /// The [`CompileFailure`] of a request that fails.
    pub fn together(&self, clock: &dyn Clock, kept: bool) -> Result<Duration, CompileFailure> {
        let shared = SemanticCompiler::new();
        let started = clock.now_monotonic();
        std::thread::scope(|scope| {
            let requests: Vec<_> = (0..SIMULTANEOUS)
                .map(|_| {
                    scope.spawn(|| {
                        let own = SemanticCompiler::new();
                        self.compile(if kept { &shared } else { &own }).map(drop)
                    })
                })
                .collect();
            requests
                .into_iter()
                .try_for_each(|request| request.join().unwrap_or(Err(CompileFailure::Internal)))
        })?;
        Ok(clock.now_monotonic().duration_since(started))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eng_7_2_the_generated_model_has_the_size_of_the_targets_and_always_the_same_bytes() {
        let shape = Shape::TARGET;
        assert_eq!(shape.total_metrics(), 1_000);
        assert_eq!(shape.total_fields(), 5_000);
        assert_eq!(shape.datasets(), 100);
        assert_eq!(shape.relationships(), 200);
        let text = String::from_utf8(documents::model(&shape)).unwrap();
        assert_eq!(text.matches("        source: ").count(), 100);
        assert_eq!(text.matches("        from: ").count(), 200);
        assert_eq!(
            text.matches("  - name: ").count(),
            1 + 100 + 5_000 + 200 + 1_000
        );
        assert_eq!(documents::model(&shape), documents::model(&shape));
        assert_eq!(
            documents::catalog_schema(&shape),
            documents::catalog_schema(&shape)
        );
    }

    #[test]
    fn eng_7_2_a_smaller_model_compiles_to_the_same_plan_with_a_kept_model() {
        let shape = Shape {
            facts: 2,
            dimensions: 4,
            joins: 3,
            fields: 6,
            metrics: 5,
        };
        let workload = Workload::of(&shape).unwrap();
        let kept = SemanticCompiler::new();
        let first = workload.compile(&kept).unwrap();
        assert_eq!(workload.compile(&kept).unwrap(), first);
        assert_eq!(workload.compile(&SemanticCompiler::new()).unwrap(), first);
    }
}
