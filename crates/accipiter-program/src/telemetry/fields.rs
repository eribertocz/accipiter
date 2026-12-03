//! The fields of a span or an event, read through the closed set of allowed keys (OPS-5.2).
//!
//! Only a field whose key is allowed is kept, and only a value that `tracing` hands over as a
//! string, an integer, a float or a boolean. A value formatted with `Debug` or `Display`, the
//! message of an event included, is never read, so nothing outside the allowed keys can be
//! exported by mistake.

use std::collections::BTreeMap;

use opentelemetry::logs::AnyValue;
use opentelemetry::{KeyValue, Value};
use tracing::field::{Field, Visit};

/// The keys an exported attribute or metric label may have. Every other field is dropped.
///
/// None of them can hold a data value, a filter value, SQL, a token, a session ticket, a
/// receipt, a credential, a physical table name or a user identifier (OPS-5.2).
pub const ALLOWED_KEYS: [&str; 12] = [
    "request_id",
    "code",
    "door",
    "lane",
    "outcome",
    "stage",
    "tier",
    "reason",
    "source",
    "issuer",
    "kind",
    "type",
];

/// The keys read from a metric observation: its labels, and `metric` and `value`, which name
/// the metric and carry the observed value and are never exported as labels.
pub const METRIC_KEYS: [&str; 14] = [
    "request_id",
    "code",
    "door",
    "lane",
    "outcome",
    "stage",
    "tier",
    "reason",
    "source",
    "issuer",
    "kind",
    "type",
    "metric",
    "value",
];

/// The keys read from an entry of the restricted technical log (OPS-5.3). `detail` carries the
/// internal detail of an error (ERR-1.6): it is written only to that log, never exported.
pub const RESTRICTED_KEYS: [&str; 3] = ["request_id", "code", "detail"];

/// One value a field may have.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// A string.
    Text(String),
    /// An unsigned integer.
    Unsigned(u64),
    /// A signed integer.
    Signed(i64),
    /// A float.
    Float(f64),
    /// A boolean.
    Boolean(bool),
}

impl FieldValue {
    /// The value as an OpenTelemetry value.
    pub fn to_value(&self) -> Value {
        match self {
            Self::Text(text) => Value::from(text.clone()),
            Self::Unsigned(number) => {
                i64::try_from(*number).map_or_else(|_| Value::from(f64_of(*number)), Value::from)
            }
            Self::Signed(number) => Value::from(*number),
            Self::Float(number) => Value::from(*number),
            Self::Boolean(flag) => Value::from(*flag),
        }
    }

    /// The value as the value of a log attribute.
    pub fn to_any_value(&self) -> AnyValue {
        match self.to_value() {
            Value::Bool(flag) => AnyValue::Boolean(flag),
            Value::I64(number) => AnyValue::Int(number),
            Value::F64(number) => AnyValue::Double(number),
            other => AnyValue::from(other.as_str().into_owned()),
        }
    }

    /// The value as text, when it is a string.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// `number` as a float, rounded to the nearest representable value.
#[allow(
    clippy::cast_precision_loss,
    reason = "only a count above i64::MAX, which no metric reaches, is rounded"
)]
const fn f64_of(number: u64) -> f64 {
    number as f64
}

/// The fields kept from a span or an event, by key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    values: BTreeMap<&'static str, FieldValue>,
    accepted: &'static [&'static str],
}

impl Fields {
    /// An empty set of fields that keeps only the keys of `accepted`.
    pub const fn accepting(accepted: &'static [&'static str]) -> Self {
        Self {
            values: BTreeMap::new(),
            accepted,
        }
    }

    /// The value of `key`, if it was kept.
    pub fn get(&self, key: &str) -> Option<&FieldValue> {
        self.values.get(key)
    }

    /// The text of `key`, if it was kept and is a string.
    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(FieldValue::text)
    }

    /// The kept fields whose key is one of [`ALLOWED_KEYS`], as attributes.
    pub fn attributes(&self) -> Vec<KeyValue> {
        self.values
            .iter()
            .filter(|(key, _)| ALLOWED_KEYS.contains(key))
            .map(|(key, value)| KeyValue::new(*key, value.to_value()))
            .collect()
    }

    /// The kept fields whose key is one of [`ALLOWED_KEYS`], as log attributes.
    pub fn log_attributes(&self) -> Vec<(&'static str, AnyValue)> {
        self.values
            .iter()
            .filter(|(key, _)| ALLOWED_KEYS.contains(key))
            .map(|(key, value)| (*key, value.to_any_value()))
            .collect()
    }

    /// Adds every field of `other` that this set has not.
    pub fn inherit(&mut self, other: &Self) {
        for (key, value) in &other.values {
            self.values.entry(*key).or_insert_with(|| value.clone());
        }
    }

    /// Adds the field `key` of `other`, when `other` has it and this set accepts it.
    pub fn inherit_only(&mut self, other: &Self, key: &str) {
        if let (Some(accepted), Some(value)) = (
            self.accepted.iter().find(|accepted| **accepted == key),
            other.get(key),
        ) {
            self.values.insert(accepted, value.clone());
        }
    }

    fn keep(&mut self, field: &Field, value: FieldValue) {
        let name = field.name();
        if let Some(key) = self.accepted.iter().find(|key| **key == name) {
            self.values.insert(key, value);
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.keep(field, FieldValue::Text(value.to_owned()));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.keep(field, FieldValue::Unsigned(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.keep(field, FieldValue::Signed(value));
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.keep(field, FieldValue::Float(value));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.keep(field, FieldValue::Boolean(value));
    }

    fn record_debug(&mut self, _field: &Field, _value: &dyn std::fmt::Debug) {}
}
