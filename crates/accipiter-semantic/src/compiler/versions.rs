//! What a plan states of the versions of its data: the relations its cache key covers, and the
//! base of each summary among them (CCH-2.1, CCH-2.4c).

use std::collections::BTreeSet;

use accipiter_ports::{CompiledPlan, PlanVersions};
use serde::Deserialize;

use crate::inputs::LoadedModel;

/// What is read of the Menura document of a plan. The rest of it is not even kept.
#[derive(Deserialize)]
struct Stated {
    cache_key: StatedKey,
    lineage: Vec<StatedLineage>,
}

#[derive(Deserialize)]
struct StatedKey {
    data_versions: Option<Vec<StatedVersion>>,
}

#[derive(Deserialize)]
struct StatedVersion {
    source: String,
}

#[derive(Deserialize)]
struct StatedLineage {
    summary: Option<String>,
}

/// What `plan`, compiled on `model`, states. The bases of the summaries are asked of Menura only
/// for a plan that uses one, once for each loaded model.
pub(super) async fn plan_versions(plan: &CompiledPlan, model: Option<LoadedModel>) -> PlanVersions {
    let Ok(stated) = serde_json::from_slice::<Stated>(plan.document.bytes()) else {
        return PlanVersions::Unknown;
    };
    let Some(versions) = stated.cache_key.data_versions else {
        return PlanVersions::Unknown;
    };
    let read = versions.into_iter().map(|version| version.source).collect();
    let summarized = stated.lineage.iter().any(|entry| entry.summary.is_some());
    let relations = if summarized {
        with_bases(read, model).await
    } else {
        Some(read)
    };
    PlanVersions::Known { relations }
}

/// The relations `read` with the base of each summary among them, also when that base is itself a
/// summary; `None` when Menura does not state the bases.
async fn with_bases(
    read: BTreeSet<String>,
    model: Option<LoadedModel>,
) -> Option<BTreeSet<String>> {
    let bases = model?.summary_bases_awaited().await?;
    let mut relations = BTreeSet::new();
    let mut pending: Vec<String> = read.into_iter().collect();
    while let Some(relation) = pending.pop() {
        if !relations.contains(&relation) {
            pending.extend(bases.get(&relation).into_iter().flatten().cloned());
            relations.insert(relation);
        }
    }
    Some(relations)
}
