//! Chains written by hand: records of invented content at chosen instants, chained as AUD-6.2
//! states, stored as groups (AUD-6.5).

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::ObjectKey;
use serde_json::{Map, Value, json};

use super::{MemoryStore, recomputed_hash};

/// A chain built record by record.
pub struct RawChain {
    pub chain_id: String,
    pub records: Vec<Map<String, Value>>,
}

impl RawChain {
    pub fn new(chain_id: &str) -> Self {
        Self {
            chain_id: chain_id.to_owned(),
            records: Vec::new(),
        }
    }

    /// Adds the record of `body` at the instant `time`, after the last one.
    pub fn push(&mut self, time: &str, body: Value) -> &mut Self {
        let Value::Object(mut record) = body else {
            panic!("a body is an object");
        };
        let seq = self.records.len() as u64 + 1;
        let prev_hash = self.records.last().map(|last| last["hash"].clone());
        record.insert("contract".to_owned(), json!("accipiter.audit_record"));
        record.insert("contract_version".to_owned(), json!("1.0.0"));
        record.insert("chain_id".to_owned(), json!(self.chain_id));
        record.insert("seq".to_owned(), json!(seq));
        record.insert("prev_hash".to_owned(), prev_hash.unwrap_or(Value::Null));
        record.insert("time".to_owned(), json!(time));
        let hash = recomputed_hash(&record);
        record.insert("hash".to_owned(), json!(hash));
        self.records.push(record);
        self
    }

    /// Stores the records as groups of `sizes` records, in order; the rest as one group.
    pub fn write_groups(&self, store: &MemoryStore, sizes: &[usize]) {
        let mut start = 0;
        let mut ends: Vec<usize> = sizes
            .iter()
            .scan(0, |end, size| {
                *end += size;
                Some(*end)
            })
            .collect();
        if ends.last().copied().unwrap_or(0) < self.records.len() {
            ends.push(self.records.len());
        }
        for end in ends {
            self.write_group(store, start..end);
            start = end;
        }
    }

    /// Stores the records of `range` (by index) as one group.
    pub fn write_group(&self, store: &MemoryStore, range: std::ops::Range<usize>) {
        let seq = range.start as u64 + 1;
        let records = self.records[range].iter().cloned().map(Value::Object);
        self.store_at(store, seq, &Value::Array(records.collect()));
    }

    /// Stores the record at `index` as an object that is not an array (AUD-6.5).
    pub fn write_outside_an_array(&self, store: &MemoryStore, index: usize) {
        let record = Value::Object(self.records[index].clone());
        self.store_at(store, index as u64 + 1, &record);
    }

    fn store_at(&self, store: &MemoryStore, seq: u64, content: &Value) {
        let key = ObjectKey::new(&format!("audit/{}/{seq:020}.json", self.chain_id)).unwrap();
        let bytes = canonical_json(content).unwrap().into_bytes();
        store.objects.lock().unwrap().insert(key, bytes);
    }
}

/// The body of a record of kind `request` of `phase` for the request `number` of `subject` at
/// `door`.
fn request(phase: &str, number: u16, subject: &str, door: &str) -> Value {
    json!({
        "kind": "request",
        "phase": phase,
        "purpose": "query",
        "request_id": format!("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f{number:04x}"),
        "door": door,
        "identity": { "issuer_id": "company", "subject": subject, "user_type": "internal" },
        "session_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f9999",
    })
}

/// The body of the start record of the request `number`, asking for `metrics` and `dimensions`.
pub fn request_start(
    number: u16,
    subject: &str,
    door: &str,
    metrics: &[&str],
    dimensions: &[&str],
) -> Value {
    let mut body = request("start", number, subject, door);
    body["asked"] = json!({ "metrics": metrics, "dimensions": dimensions, "form": "query" });
    body
}

/// The body of the end record of the request `number`, with the status `status`.
pub fn request_end(number: u16, subject: &str, door: &str, status: &str) -> Value {
    let mut body = request("end", number, subject, door);
    let mut outcome = json!({ "status": status, "rows": 3, "cache": false, "receipt_id": "r-1" });
    if status == "error" {
        outcome["code"] = json!("ACC_LIM_RATE");
    }
    body["outcome"] = outcome;
    body
}
