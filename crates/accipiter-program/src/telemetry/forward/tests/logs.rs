//! Reading the log records of an `ExportLogsServiceRequest`, as a receiver would.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::telemetry::tests::protobuf::{fields, messages};

/// One log record of a request, with the resource it came with.
#[derive(Clone, Debug)]
pub struct ReceivedLog {
    /// `time_unix_nano`.
    pub time: u64,
    /// `observed_time_unix_nano`.
    pub observed: u64,
    /// `severity_number`.
    pub severity: u64,
    /// `event_name`.
    pub event_name: String,
    /// `body`, a string.
    pub body: String,
    /// The attributes of the log record.
    pub attributes: BTreeMap<String, Value>,
    /// The attributes of its resource.
    pub resource: BTreeMap<String, Value>,
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

/// An `AnyValue`: a string (1) or an integer (3).
fn any_value(bytes: &[u8]) -> Value {
    let field = fields(bytes).remove(0);
    match field.number {
        1 => Value::String(text(field.bytes)),
        3 => Value::from(field.varint),
        other => panic!("unexpected value field {other}"),
    }
}

/// The `KeyValue` messages `number` of `bytes`.
fn attributes(bytes: &[u8], number: u64) -> BTreeMap<String, Value> {
    messages(bytes, number)
        .iter()
        .map(|pair| {
            let key = text(messages(pair, 1).remove(0));
            (key, any_value(&messages(pair, 2).remove(0)))
        })
        .collect()
}

fn fixed64(bytes: &[u8], number: u64) -> u64 {
    fields(bytes)
        .into_iter()
        .find(|field| field.number == number)
        .map_or(0, |field| field.fixed64)
}

fn varint(bytes: &[u8], number: u64) -> u64 {
    fields(bytes)
        .into_iter()
        .find(|field| field.number == number)
        .map_or(0, |field| field.varint)
}

/// The log records of `request`: resource logs (1) with their resource (1) and scope logs (2),
/// whose log records (2) hold `time_unix_nano` (1), `severity_number` (2), `body` (5),
/// attributes (6), `observed_time_unix_nano` (11) and `event_name` (12).
pub fn received_logs(request: &[u8]) -> Vec<ReceivedLog> {
    let mut found = Vec::new();
    for resource_logs in messages(request, 1) {
        let resource = attributes(&messages(&resource_logs, 1).remove(0), 1);
        for scope in messages(&resource_logs, 2) {
            for record in messages(&scope, 2) {
                let body = any_value(&messages(&record, 5).remove(0));
                found.push(ReceivedLog {
                    time: fixed64(&record, 1),
                    observed: fixed64(&record, 11),
                    severity: varint(&record, 2),
                    event_name: text(messages(&record, 12).remove(0)),
                    body: body.as_str().unwrap().to_owned(),
                    attributes: attributes(&record, 6),
                    resource: resource.clone(),
                });
            }
        }
    }
    found
}
