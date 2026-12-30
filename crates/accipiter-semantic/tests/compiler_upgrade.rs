//! Two replicas that compile with two versions of Menura share the cache tier during an upgrade
//! (CCH-1, RDM-5.3): what the published Menura 1.7.0 answered to the recorded calls of its
//! conformance data (TST-3.5) is compared with what the version of TEC-3 answers. Without that
//! data the test skips with one line, or fails when `CI` is set.

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use common::upstream;
use menura_core::{
    CompileResult, Handle, LoadOptions, compile, load, parse_compile_options, parse_load_options,
    plan_json, with_state,
};
use serde_json::Value;

/// The recorded calls of the earlier version.
const RECORDED: &str = "compat/1.7.0";

/// What an entry of the cache gives and its plan decides: the statement, its values, the columns
/// of the result and the data it reads.
const DECIDED: [&str; 6] = [
    "/sql",
    "/parameters",
    "/result_schema",
    "/dialect",
    "/data_source",
    "/cache_key/data_versions",
];

/// The recorded document `hash`.
fn document(hash: &Value) -> Vec<u8> {
    upstream(&format!("{RECORDED}/documents/{}", hash.as_str().unwrap())).unwrap()
}

/// The argument `name` of `call`: a recorded document, or the text of its options.
fn argument(call: &Value, name: &str) -> Option<Vec<u8>> {
    let arguments = call["arguments"].as_array().unwrap();
    let argument = arguments.iter().find(|argument| argument[0] == name)?;
    let options = &argument[1]["options"];
    Some(if options.is_null() {
        document(&argument[1]["document"])
    } else {
        serde_json::to_vec(options).unwrap()
    })
}

/// The loaded model of `call`.
fn handle(call: &Value) -> Handle {
    let options = argument(call, "load_options").map_or_else(LoadOptions::default, |options| {
        parse_load_options(&options).unwrap()
    });
    let model = argument(call, "model").unwrap();
    let schema = argument(call, "catalog_schema").unwrap();
    let handle = load(&model, &schema, None, &options).unwrap();
    match argument(call, "catalog_state") {
        Some(state) => with_state(&handle, &state),
        None => handle,
    }
}

/// Whether the recorded version answered `call` with a plan.
fn was_compiled(call: &Value) -> bool {
    call["output"]["is_error"] == false
}

/// The plan that the version of TEC-3 gives to `call`, or `None` when both versions refuse it. The
/// error names the case of a question that only this one refuses: it would stop working with the
/// upgrade.
fn plan_now(call: &Value) -> Result<Option<Value>, String> {
    let options = parse_compile_options(&argument(call, "compile_options").unwrap()).unwrap();
    let query = argument(call, "query").unwrap();
    let context = argument(call, "security_context").unwrap();
    match compile(&handle(call), &query, &context, &options).result {
        CompileResult::Plan(plan) => {
            Ok(serde_json::from_slice(plan_json(&plan).unwrap().as_ref()).unwrap())
        }
        refused if was_compiled(call) => {
            Err(format!("{} stops compiling: {refused:?}", call["case"]))
        }
        _ => Ok(None),
    }
}

/// The recorded calls of `compile`, without those that name a binding of the result, which
/// Accipiter never does.
fn recorded_calls() -> Option<Vec<Value>> {
    let calls = upstream(&format!("{RECORDED}/calls.json"))?;
    let calls: Value = serde_json::from_slice(&calls).unwrap();
    let calls = calls["calls"].as_array().unwrap().iter();
    let compiled = calls.filter(|call| {
        call["command"] == "compile" && !call["arguments"].to_string().contains("result_binding")
    });
    Some(compiled.cloned().collect())
}

/// What an entry stored by the replica that made `plan` gives.
fn decided(plan: &Value) -> [Value; 6] {
    DECIDED.map(|member| plan.pointer(member).unwrap().clone())
}

/// The plans of every recorded question meet in one tier, whichever version made them: a key
/// that two of them share gives what both would have executed.
#[test]
fn cch_1_1_an_equal_key_of_two_versions_of_the_compiler_is_an_equal_plan() {
    let Some(calls) = recorded_calls() else {
        return;
    };
    let mut tier = BTreeMap::new();
    let (mut stored, mut found) = (0, 0);
    for call in calls.iter().filter(|call| was_compiled(call)) {
        let plan: Value = serde_json::from_slice(&document(&call["output"]["document"])).unwrap();
        assert_eq!(plan["producer"]["compiler_version"], "1.7.0");
        let entry = decided(&plan);
        let kept = tier.entry(plan["cache_key"]["key"].to_string());
        assert_eq!(*kept.or_insert_with(|| entry.clone()), entry);
        stored += 1;
    }
    // The other replica compiles every question, also those that the earlier version refused.
    for call in &calls {
        let Some(plan) = plan_now(call).unwrap() else {
            continue;
        };
        assert_ne!(plan["producer"]["compiler_version"], "1.7.0");
        let entry = decided(&plan);
        let kept = tier.entry(plan["cache_key"]["key"].to_string());
        found += usize::from(matches!(kept, Entry::Occupied(_)));
        assert_eq!(
            *kept.or_insert_with(|| entry.clone()),
            entry,
            "{}",
            call["case"]
        );
    }
    assert!(stored > 400, "{stored}");
    assert!(found > 0, "no key is shared: the test compares nothing");
}

#[test]
fn cch_1_1_a_question_that_stops_compiling_with_the_upgrade_is_named_by_its_case() {
    let Some(calls) = recorded_calls() else {
        return;
    };
    let refused = |call: &&Value| !was_compiled(call) && plan_now(call) == Ok(None);
    let mut call = calls.iter().find(refused).unwrap().clone();
    call["case"] = "a question".into();
    call["output"]["is_error"] = false.into();
    let stopped = plan_now(&call).unwrap_err();
    assert!(
        stopped.contains("\"a question\" stops compiling"),
        "{stopped}"
    );
}
