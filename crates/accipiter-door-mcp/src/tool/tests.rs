use super::*;

/// The text of `schema` for a member of the origin `origin`.
fn marks(schema: &Value) -> Vec<&str> {
    match schema {
        Value::Object(members) => {
            let own = members.get("x-accipiter-origin").and_then(Value::as_str);
            own.into_iter()
                .chain(members.values().flat_map(marks))
                .collect()
        }
        Value::Array(items) => items.iter().flat_map(marks).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn mcp_5_3_every_mark_is_model_or_data() {
    for tool in Tool::ALL {
        let schema = schema::answers::of(tool);
        let marks = marks(&schema);
        assert!(marks.iter().all(|mark| ["model", "data"].contains(mark)));
        assert!(!marks.is_empty(), "{tool:?}: its error has texts of Menura");
    }
}

#[test]
fn mcp_3_1_a_tool_is_known_by_its_exact_name() {
    for tool in Tool::ALL {
        assert_eq!(Tool::named(tool.name()), Some(tool));
    }
    for name in ["", "Query", "query ", "start_export", "check_query"] {
        assert_eq!(Tool::named(name), None, "{name}");
    }
}
