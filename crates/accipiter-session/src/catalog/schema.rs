//! The Mergus manifest contract, schema v1 at `VERSION` 1.5.0
//! (`schemas/mergus_manifest/v1/schema.json` of Mergus, MG-REQ-0253, ADM-2.8), and the check of a
//! document against it.
//!
//! The schema uses a subset of JSON Schema: each node has one type, every object is closed
//! (`additionalProperties: false`) and lists its required members, and a string may be limited
//! to a constant or a list of values. The tables below are that schema, node for node; a manifest
//! that does not match them is not adopted (SES-6.2). The optional members that a version adds are
//! listed, so a manifest of an earlier version matches too; `base_manifest_id` and
//! `source_commit`, of 1.4.0, and the `fingerprint` of a table, of 1.5.0, are accepted and never
//! read.

use serde_json::{Map, Value};

/// What one node of the schema accepts.
#[derive(Debug)]
pub(super) enum Node {
    /// Any string.
    Text,
    /// A string from the list.
    OneOf(&'static [&'static str]),
    /// The integer.
    Exactly(u64),
    /// Any integer.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// An array whose items all match the node.
    ArrayOf(&'static Node),
    /// A closed object with these members.
    Object(&'static [Member]),
}

/// One member of an object: its name, what it accepts and whether it is required.
#[derive(Debug)]
pub(super) struct Member {
    name: &'static str,
    node: Node,
    required: bool,
}

const fn required(name: &'static str, node: Node) -> Member {
    Member {
        name,
        node,
        required: true,
    }
}

const fn optional(name: &'static str, node: Node) -> Member {
    Member {
        name,
        node,
        required: false,
    }
}

const DOCUMENT_ID: Node = Node::Object(&[
    required("origin", Node::Text),
    required("snapshot", Node::Text),
]);

const CATALOG: Node = Node::Object(&[
    required("engine", Node::OneOf(&["ducklake"])),
    required("location", Node::Text),
    optional("data_path", Node::Text),
    required("snapshot_id", Node::Text),
]);

const FRESHNESS: Node = Node::Object(&[
    optional("data_as_of", Node::Text),
    optional("fresh", Node::Text),
]);

const PIN: Node = Node::Object(&[
    required(
        "kind",
        Node::OneOf(&[
            "ducklake_snapshot",
            "iceberg_snapshot",
            "delta_version",
            "parquet_files",
            "connect",
            "clickhouse_table",
            "live",
        ]),
    ),
    optional("snapshot_id", Node::Text),
    optional("version", Node::Text),
    optional("files", Node::ArrayOf(&Node::Text)),
    optional("table", Node::Text),
]);

const QUALITY: Node = Node::Object(&[
    required("status", Node::OneOf(&["passed", "warned", "failed"])),
    required("passed", Node::Integer),
    required("warned", Node::Integer),
    required("failed", Node::Integer),
]);

const HEALTH: Node = Node::Object(&[
    required("status", Node::OneOf(&["healthy", "stale", "degraded"])),
    optional("reason", Node::Text),
]);

const PII_COLUMN: Node = Node::Object(&[
    required("column", Node::Text),
    required(
        "labels",
        Node::ArrayOf(&Node::OneOf(&["pii", "pseudonymized"])),
    ),
]);

const TABLE: Node = Node::Object(&[
    required("name", Node::Text),
    required("physical", Node::Text),
    optional("definition", Node::Text),
    optional("fingerprint", Node::Text),
    required("level", Node::OneOf(&["A", "A-ext", "B", "C", "C+", "F"])),
    required("engine", Node::Text),
    required("location", Node::Text),
    required("encrypted", Node::Boolean),
    optional("data_version", Node::Text),
    optional("data_token", Node::Text),
    optional("row_count", Node::Integer),
    required("live", Node::Boolean),
    required("freshness", FRESHNESS),
    required("pin", PIN),
    required("quality", QUALITY),
    required("health", HEALTH),
    optional("pii", Node::ArrayOf(&PII_COLUMN)),
]);

/// The manifest, schema v1.
pub(super) const MANIFEST: Node = Node::Object(&[
    required("contract", Node::OneOf(&["mergus_manifest"])),
    required("contract_version", Node::Exactly(1)),
    required("manifest_id", Node::Text),
    required("environment", Node::Text),
    optional("previous_manifest_id", Node::Text),
    optional("base_manifest_id", Node::Text),
    required("schema_document_id", DOCUMENT_ID),
    required("state_document_id", DOCUMENT_ID),
    required("published_at", Node::Text),
    required("readable_until", Node::Text),
    required("catalogs", Node::ArrayOf(&CATALOG)),
    required("tables", Node::ArrayOf(&TABLE)),
    required("model_hash", Node::Text),
    required("run_id", Node::Text),
    required("mergus_version", Node::Text),
    optional("source_commit", Node::Text),
    optional("previous_hash", Node::Text),
    required("hash", Node::Text),
]);

/// The pointer `envs/<environment>/latest` (MG-REQ-0253.4 and the pointer rows of the
/// manifest-schema tables).
pub(super) const POINTER: Node = Node::Object(&[
    required("manifest_id", Node::Text),
    required("moved_at", Node::Text),
]);

/// Whether `value` matches `node`.
pub(super) fn matches(value: &Value, node: &Node) -> bool {
    match (node, value) {
        (Node::Text, Value::String(_)) | (Node::Boolean, Value::Bool(_)) => true,
        (Node::OneOf(allowed), Value::String(text)) => allowed.contains(&text.as_str()),
        (Node::Exactly(expected), Value::Number(number)) => number.as_u64() == Some(*expected),
        (Node::Integer, Value::Number(number)) => number.is_i64() || number.is_u64(),
        (Node::ArrayOf(item), Value::Array(items)) => {
            items.iter().all(|value| matches(value, item))
        }
        (Node::Object(members), Value::Object(object)) => object_matches(object, members),
        _ => false,
    }
}

/// Whether `object` has every required member, no other member than `members`, and each member
/// matching its node.
fn object_matches(object: &Map<String, Value>, members: &[Member]) -> bool {
    let known = object
        .keys()
        .all(|name| members.iter().any(|member| member.name == name));
    known
        && members.iter().all(|member| match object.get(member.name) {
            Some(value) => matches(value, &member.node),
            None => !member.required,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ses_6_2_the_pointer_is_a_closed_object_of_two_strings() {
        let pointer = json!({"manifest_id": "4bf92f3577b34da6a3ce929d0e0e4736", "moved_at": "x"});
        assert!(matches(&pointer, &POINTER));
        for value in [
            json!({"manifest_id": "4bf92f3577b34da6a3ce929d0e0e4736"}),
            json!({"manifest_id": "a", "moved_at": "x", "other": "y"}),
            json!({"manifest_id": 1, "moved_at": "x"}),
            json!({"manifest_id": null, "moved_at": "x"}),
            json!(["manifest_id", "moved_at"]),
        ] {
            assert!(!matches(&value, &POINTER), "{value}");
        }
    }

    #[test]
    fn adm_2_8_the_optional_members_of_contract_1_3_0_are_accepted() {
        let catalog = json!({"engine": "ducklake", "location": "ducklake:sqlite:/a.sqlite",
            "data_path": "s3://lake/gold/", "snapshot_id": "42"});
        assert!(matches(&catalog, &CATALOG));
        let mut table = json!({"name": "orders", "physical": "gold.main.orders",
            "definition": "ab", "level": "A", "engine": "ducklake", "location": "x",
            "encrypted": false, "live": false, "freshness": {},
            "pin": {"kind": "ducklake_snapshot"},
            "quality": {"status": "passed", "passed": 1, "warned": 0, "failed": 0},
            "health": {"status": "healthy"},
            "pii": [{"column": "email", "labels": ["pii", "pseudonymized"]}]});
        assert!(matches(&table, &TABLE));
        for pii in [
            json!([{"column": "email", "labels": ["secret"]}]),
            json!([{"column": "email"}]),
            json!([{"labels": ["pii"]}]),
            json!([{"column": "email", "labels": ["pii"], "other": 1}]),
            json!({"column": "email", "labels": ["pii"]}),
        ] {
            table["pii"] = pii.clone();
            assert!(!matches(&table, &TABLE), "{pii}");
        }
        assert!(!matches(
            &json!({"engine": "ducklake", "location": "x",
            "data_path": 1, "snapshot_id": "42"}),
            &CATALOG
        ));
    }

    #[test]
    fn ses_6_2_integers_constants_and_lists_follow_the_schema() {
        assert!(matches(&json!(1), &Node::Exactly(1)));
        assert!(!matches(&json!(2), &Node::Exactly(1)));
        assert!(!matches(&json!("1"), &Node::Exactly(1)));
        assert!(matches(&json!(-3), &Node::Integer));
        assert!(!matches(&json!(1.5), &Node::Integer));
        assert!(matches(&json!(["a", "b"]), &Node::ArrayOf(&Node::Text)));
        assert!(!matches(&json!(["a", 1]), &Node::ArrayOf(&Node::Text)));
        assert!(!matches(&json!("D"), &Node::OneOf(&["A", "B"])));
    }
}
