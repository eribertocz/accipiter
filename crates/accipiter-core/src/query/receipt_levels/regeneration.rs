//! The regeneration of the auditor and operator levels (RCP-5.2, RCP-5.2a): the request and the
//! security context of the sealed part of the start record, decrypted with the key of its period
//! (AUD-5.3), compiled again with the model version and the publication it pinned, at its
//! reference time and time zone. The `plan_hash` is checked against the recorded one; nothing
//! regenerated is stored, logged or traced.

use std::collections::BTreeSet;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_ports::{
    ActiveModel, AlarmChange, AlarmEvent, AuditEvent, CompileRequest, CompiledPlan, Identity,
    IssuerId, KeptRequest, Lane, ListedPublication, ManifestId, ModelVersion, PlanDetail,
    SealedContent, Subject, UserType, UtcTimestamp,
};
use serde_json::{Map, Value, json};

use super::{failure, read_failure};
use crate::query::{QueryPath, failures};

/// The alarm of a regeneration that does not match (RCP-5.2, ADM-6.3).
const MISMATCH_ALARM: &str = "regeneration_mismatch";

/// The notice of content regenerated with another compiler version (RCP-5.2a).
const OTHER_COMPILER_VERSION: &str = "other_compiler_version";

/// The decrypted sealed part of a start record. It holds values: it is never returned, logged
/// or traced (AUD-5.3).
pub(in crate::query) struct Unsealed(pub(in crate::query) SealedContent);

/// A plan compiled again, and what the levels show of it.
pub(in crate::query) struct Regenerated {
    /// `regeneration_notice`: `other_compiler_version` or none.
    pub(in crate::query) notice: Option<&'static str>,
    /// What the levels show of the plan.
    pub(in crate::query) detail: PlanDetail,
    /// The logical names and versions of the tables read, sorted by name (RCP-2.3).
    tables: Vec<(String, Option<String>)>,
}

impl Regenerated {
    /// `tables`: each `{"table", "version"}`, sorted by `table` (RCP-6.4a, RCP-2.3).
    pub(in crate::query) fn tables(&self) -> Vec<Value> {
        self.tables
            .iter()
            .map(|(table, version)| json!({ "table": table, "version": version }))
            .collect()
    }
}

/// What the start record pinned (RCP-5.2a).
struct PinnedThen {
    model: ModelVersion,
    manifest_id: ManifestId,
    reference_time: String,
    time_zone: String,
}

impl QueryPath {
    /// The sealed part of `request`, decrypted (AUD-5.3), answering `reading`.
    pub(in crate::query) async fn unseal(
        &self,
        request: &KeptRequest,
        reading: RequestId,
    ) -> Result<Unsealed, Box<ErrorDocument>> {
        self.components
            .regeneration
            .history
            .unseal(request)
            .await
            .map(Unsealed)
            .map_err(|error| read_failure(error, reading))
    }

    /// The plan of `request` compiled again from `unsealed`, checked against the recorded
    /// `plan_hash` and compiler (RCP-5.2).
    pub(in crate::query) async fn regenerate(
        &self,
        request: &KeptRequest,
        unsealed: &Unsealed,
        reading: RequestId,
    ) -> Result<Regenerated, Box<ErrorDocument>> {
        let internal = || failure(ErrorCode::Internal, reading);
        let start = request.start();
        let pinned = pinned_then(start).ok_or_else(internal)?;
        let (model, publication) = self.inputs_then(&pinned, reading).await?;
        let identity = identity_then(start, &unsealed.0).ok_or_else(internal)?;
        let question: Request =
            accipiter_contracts::read_value(unsealed.0.request()).map_err(|_| internal())?;
        let compiler = &self.components.compiler;
        let compiling = CompileRequest {
            model: &model,
            publication: publication.publication(),
            question: &question.form,
            time_zone: &pinned.time_zone,
            reference_time: &pinned.reference_time,
            identity: &identity,
        };
        compiler.prepare(&compiling).await;
        let outcome = compiler.compile(&compiling);
        let Ok(plan) = outcome else {
            return Err(self.not_compiled(start, reading).await);
        };
        let notice = self.check(start, &plan, reading).await?;
        let detail = compiler.detail(&compiling, &plan).map_err(|_| internal())?;
        Ok(Regenerated {
            notice,
            detail,
            tables: tables_read(&publication, &plan),
        })
    }

    /// The model version and the publication of `pinned`; `ACC_RCP_REGENERATION_UNAVAILABLE`
    /// when either cannot be read (RCP-5.2a).
    async fn inputs_then(
        &self,
        pinned: &PinnedThen,
        reading: RequestId,
    ) -> Result<(ActiveModel, ListedPublication), Box<ErrorDocument>> {
        let unavailable = || failure(ErrorCode::RcpRegenerationUnavailable, reading);
        let content = self
            .components
            .regeneration
            .model_versions
            .model_content(&pinned.model)
            .await
            .map_err(|_| unavailable())?;
        let publication = self
            .components
            .regeneration
            .adoptions
            .by_manifest_id(&pinned.manifest_id)
            .await
            .ok()
            .flatten()
            .ok_or_else(unavailable)?;
        let model = ActiveModel::new(
            pinned.model.clone(),
            UtcTimestamp::from_unix_nanoseconds(0),
            content,
        );
        Ok((model, publication))
    }

    /// The notice of `plan` against the recorded `plan.plan_hash` and `plan.producer` of
    /// `start`: none when both match; `other_compiler_version` when the compiler changed; and
    /// with the same compiler and another `plan_hash`, `ACC_RCP_REGENERATION_MISMATCH` and its
    /// alarm (RCP-5.2, OPS-5.7).
    async fn check(
        &self,
        start: &Map<String, Value>,
        plan: &CompiledPlan,
        reading: RequestId,
    ) -> Result<Option<&'static str>, Box<ErrorDocument>> {
        if recorded(start, "producer") != Some(plan.facts.producer.as_str()) {
            return Ok(Some(OTHER_COMPILER_VERSION));
        }
        if recorded(start, "plan_hash") == Some(plan.facts.plan_hash.as_str()) {
            return Ok(None);
        }
        Err(self.mismatch(reading).await)
    }

    /// The failure of a request that does not compile again: with the recorded compiler,
    /// `ACC_RCP_REGENERATION_MISMATCH` and its alarm, since the same inputs compiled before;
    /// with another compiler, `ACC_RCP_REGENERATION_UNAVAILABLE`, since Menura does not promise
    /// to compile the same request across versions (RCP-5.2, RCP-5.2a).
    async fn not_compiled(
        &self,
        start: &Map<String, Value>,
        reading: RequestId,
    ) -> Box<ErrorDocument> {
        let current = self.components.compiler.producer();
        if current.is_some() && recorded(start, "producer") == current.as_deref() {
            self.mismatch(reading).await
        } else {
            failure(ErrorCode::RcpRegenerationUnavailable, reading)
        }
    }

    /// `ACC_RCP_REGENERATION_MISMATCH`, after its alarm is counted and recorded (RCP-5.2,
    /// OPS-5.7).
    async fn mismatch(&self, reading: RequestId) -> Box<ErrorDocument> {
        failures::alarm(MISMATCH_ALARM);
        let alarm = AuditEvent::Alarm(AlarmEvent {
            alarm_type: MISMATCH_ALARM,
            change: AlarmChange::Opened,
        });
        let _recorded = self.components.audit.record(&alarm).await;
        failure(ErrorCode::RcpRegenerationMismatch, reading)
    }
}

/// The member `name` of `plan` in the start record `start`.
fn recorded<'a>(start: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    start.get("plan")?.get(name)?.as_str()
}

/// The `pinned` member of a start record.
fn pinned_then(start: &Map<String, Value>) -> Option<PinnedThen> {
    let pinned = start.get("pinned")?;
    let text = |name: &str| pinned.get(name)?.as_str();
    Some(PinnedThen {
        model: ModelVersion::new(text("model")?)?,
        manifest_id: ManifestId::new(text("manifest_id")?)?,
        reference_time: text("reference_time")?.to_owned(),
        time_zone: text("time_zone")?.to_owned(),
    })
}

/// The identity the request was compiled for: its issuer, subject, user type, actor, scopes and
/// lane from the clear part of `start`, and the roles and attributes of the sealed security
/// context, as the compiler received them (AUD-3.2, REC-6.2).
fn identity_then(start: &Map<String, Value>, sealed: &SealedContent) -> Option<Identity> {
    let identity = start.get("identity")?;
    let text = |name: &str| identity.get(name).and_then(Value::as_str);
    let user_type = match text("user_type")? {
        "internal" => UserType::Internal,
        "external" => UserType::External,
        "machine" => UserType::Machine,
        _ => return None,
    };
    let context = sealed.security_context();
    Some(Identity {
        issuer_id: IssuerId::new(text("issuer_id")?.to_owned()).ok()?,
        subject: Subject::new(text("subject")?.to_owned()).ok()?,
        user_type,
        lane: Lane::new(
            start
                .get("lane")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        ),
        scopes: BTreeSet::new(),
        roles: context.roles.clone(),
        attributes: context.attributes.clone(),
        actor: text("actor").map(str::to_owned),
        token_id: text("token_id").map(str::to_owned),
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    })
}

/// The tables `plan` reads, with the versions of the pinned manifest, sorted by logical name
/// (RCP-2.3).
fn tables_read(
    publication: &ListedPublication,
    plan: &CompiledPlan,
) -> Vec<(String, Option<String>)> {
    let mut tables: Vec<(String, Option<String>)> = publication
        .publication()
        .manifest()
        .map_or_else(Vec::new, |manifest| {
            manifest
                .tables_read(&plan.facts.tables_read)
                .map(|table| (table.name.clone(), table.version().map(str::to_owned)))
                .collect()
        });
    tables.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
    tables
}
