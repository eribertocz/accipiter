//! Writing the freshness of the datasets of a caller (DIS-6).

use accipiter_core::Freshness;
use accipiter_core::interfaces::DatasetFreshness;
use serde_json::{Value, json};

/// The document of `freshness`, as DIS-6.1a writes it.
#[must_use]
pub fn freshness_value(freshness: &Freshness) -> Value {
    let publication = freshness
        .publication
        .as_ref()
        .map(|(manifest_id, published_at)| {
            json!({"manifest_id": manifest_id.as_str(), "published_at": published_at})
        });
    let datasets: Vec<Value> = freshness.datasets.iter().map(dataset_value).collect();
    json!({"publication": publication, "datasets": datasets})
}

/// The freshness of one dataset, every member present (DIS-6.1a, DIS-6.4).
fn dataset_value(dataset: &DatasetFreshness) -> Value {
    json!({
        "dataset": dataset.dataset,
        "data_as_of": dataset.data_as_of,
        "target_seconds": dataset.target_seconds,
        "age_seconds": dataset.age_seconds,
        "meets_target": dataset.meets_target,
        "status": dataset.status.text(),
    })
}
