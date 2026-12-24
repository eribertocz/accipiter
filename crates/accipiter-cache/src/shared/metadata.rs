//! What an entry of the shared tier states besides its rows (CCH-2.4, CCH-4.2a): canonical JSON,
//! inside what is encrypted.

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    CachedResult, DataVersion, DataVersions, ResultFacts, ResultKey, UtcTimestamp,
};
use serde_json::{Value, json};

/// The metadata of an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Metadata {
    pub(crate) facts: ResultFacts,
    /// The bytes of each batch for LIM-6.2, which are not those of its Arrow IPC form.
    pub(crate) batch_bytes: Vec<u64>,
    pub(crate) versions: DataVersions,
    /// The number of the last mark known when its execution began (CCH-7.4).
    pub(crate) mark: u64,
}

impl Metadata {
    /// The metadata of `result`, computed from `versions` by an execution that began when
    /// the last mark known was `mark`.
    pub(crate) fn of(result: &CachedResult, versions: DataVersions, mark: u64) -> Self {
        Self {
            facts: result.facts.clone(),
            batch_bytes: result.batches.iter().map(|batch| batch.bytes).collect(),
            versions,
            mark,
        }
    }

    /// The metadata of the entry of `place`, as text.
    pub(crate) fn text(&self, place: &ResultKey) -> Option<String> {
        let versions = self.versions.as_slice().iter();
        let versions: Vec<Value> = versions
            .map(|version| json!({"table": version.table, "token": version.token}))
            .collect();
        let document = json!({
            "batch_bytes": self.batch_bytes,
            "bytes": self.facts.bytes,
            "computed_at": self.facts.computed_at.unix_nanoseconds().to_string(),
            "dialect": place.partition.dialect,
            "engine_version": place.partition.engine_version,
            "fingerprint": self.facts.fingerprint,
            "mark": self.mark,
            "plan_hash": self.facts.plan_hash,
            "rows": self.facts.rows,
            "versions": versions,
        });
        canonical_json(&document).ok()
    }

    /// The metadata that `text` states, or `None` when it is not one.
    pub(crate) fn parse(text: &[u8]) -> Option<Self> {
        let document: Value = serde_json::from_slice(text).ok()?;
        let number = |name: &str| document.get(name)?.as_u64();
        let word = |name: &str| document.get(name)?.as_str().map(str::to_owned);
        let versions = document.get("versions")?.as_array()?.iter();
        let versions = versions.map(|version| {
            Some(DataVersion {
                table: version.get("table")?.as_str()?.to_owned(),
                token: version.get("token")?.as_str()?.to_owned(),
            })
        });
        let batch_bytes = document.get("batch_bytes")?.as_array()?.iter();
        let computed_at = word("computed_at")?.parse().ok()?;
        Some(Self {
            facts: ResultFacts {
                rows: number("rows")?,
                bytes: number("bytes")?,
                fingerprint: word("fingerprint")?,
                computed_at: UtcTimestamp::from_unix_nanoseconds(computed_at),
                plan_hash: word("plan_hash")?,
            },
            batch_bytes: batch_bytes.map(Value::as_u64).collect::<Option<_>>()?,
            versions: versions.collect::<Option<_>>()?,
            mark: number("mark")?,
        })
    }
}
