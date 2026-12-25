//! The members of `asked.filters` through the real compiler (AUD-4.11, AUD-4.12): copied from
//! the filter terms of the plan, with the values masked per term from the personal-data marks.
//! The model, its catalog and its personal columns are invented. The list `filters` of Menura 1.7.0
//! gives what the deprecated `filter` gives (RDM-5.3).

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, AskedFilter, CatalogDocuments, CompileFailure, CompileRequest,
    CompiledPlan, Compiler, FilterValue, Identity, IssuerId, Lane, ManifestId, ModelVersion,
    PersonalColumns, PlanDetail, Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::{Value, json};

/// Customers with a zone, a personal e-mail address and a score.
const MODEL: &str = r#"version: "0.1.1"
semantic_model:
  - name: crm
    custom_extensions:
      - vendor_name: COMMON
        data: '{"namespace": "menura", "version": 1, "security_context": {"roles": ["analyst"], "attributes": []}}'
    datasets:
      - name: customers
        source: crm.customers
        primary_key: [customer_id]
        fields:
          - name: customer_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: customer_id}]}
          - name: zone
            expression: {dialects: [{dialect: ANSI_SQL, expression: zone}]}
          - name: email
            expression: {dialects: [{dialect: ANSI_SQL, expression: email}]}
          - name: score
            expression: {dialects: [{dialect: ANSI_SQL, expression: score}]}
        custom_extensions:
          - vendor_name: COMMON
            data: '{"namespace": "menura", "version": 1, "access": {"mode": "roles", "roles": ["analyst"]}}'
    metrics:
      - name: customer_count
        expression: {dialects: [{dialect: ANSI_SQL, expression: COUNT(customers.customer_id)}]}
"#;

fn column(name: &str, logical_type: &Value, physical_type: &str) -> Value {
    json!({"name": name, "logical_type": logical_type, "physical_type": physical_type,
           "nullable": false})
}

fn catalog() -> CatalogDocuments {
    let integer = json!({"kind": "integer", "bits": 32, "signed": true});
    let text = json!({"kind": "text"});
    let schema = json!({
        "contract": "menura.catalog_schema",
        "contract_version": "1.1.0",
        "document_id": {"origin": "test:crm", "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": [{"source": "crm.customers", "columns": [
            column("customer_id", &integer, "INTEGER"),
            column("zone", &text, "VARCHAR"),
            column("email", &text, "VARCHAR"),
            column("score", &integer, "INTEGER"),
        ]}]
    });
    let state = json!({
        "contract": "menura.catalog_state",
        "contract_version": "1.1.0",
        "document_id": {"origin": "test:crm", "snapshot": "state-1"},
        "schema_document_id": {"origin": "test:crm", "snapshot": "1"},
        "relations": [{"source": "crm.customers", "row_count_estimate": 3,
                       "version": {"origin": "test:crm", "snapshot": "customers-1"}}]
    });
    CatalogDocuments::new(
        serde_json::to_vec(&schema).unwrap(),
        serde_json::to_vec(&state).unwrap(),
    )
}

fn publication() -> AdoptedPublication {
    let mut columns = PersonalColumns::new();
    columns.add_table("crm.customers", ["email".to_owned()]);
    AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog(),
    )
    .with_personal_columns(columns)
}

fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

/// The members of `asked.filters` of `question`, compiled by one compiler.
fn asked_filters(question: &RequestForm) -> Vec<AskedFilter> {
    compiled(question, |compiler, request, plan| {
        compiler.asked_filters(request, plan).unwrap()
    })
}

/// The values of the parameters of the detail of `question`, by position (RCP-6.5a).
fn detail_values(question: &RequestForm) -> Vec<Option<Value>> {
    let parameters = detail(question).parameters.into_iter();
    parameters.map(|parameter| parameter.value).collect()
}

/// The detail of the plan of `question` (RCP-6.4a, RCP-6.5a).
fn detail(question: &RequestForm) -> PlanDetail {
    compiled(question, |compiler, request, plan| {
        compiler.detail(request, plan).unwrap()
    })
}

/// What `read` reads of the plan of `question`, compiled by one compiler.
fn compiled<T>(
    question: &RequestForm,
    read: impl FnOnce(&SemanticCompiler, &CompileRequest<'_>, &CompiledPlan) -> T,
) -> T {
    compile(question, |compiler, request, plan| {
        read(compiler, request, &plan.unwrap())
    })
}

/// What `read` reads of the plan of `question` or of its refusal.
fn compile<T>(
    question: &RequestForm,
    read: impl FnOnce(&SemanticCompiler, &CompileRequest<'_>, Result<CompiledPlan, CompileFailure>) -> T,
) -> T {
    let model = ActiveModel::new(
        ModelVersion::new(&"c".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        MODEL.as_bytes().to_vec(),
    );
    let publication = publication();
    let identity = identity();
    let request = CompileRequest {
        model: &model,
        publication: &publication,
        question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity: &identity,
    };
    let compiler = SemanticCompiler::new();
    let plan = compiler.compile(&request);
    read(&compiler, &request, plan)
}

fn query(filter: Option<&str>) -> RequestForm {
    let mut question = json!({"dimensions": ["customers.zone"],
        "metrics": [{"metric": "customer_count", "alias": "customer_count"}]});
    if let Some(filter) = filter {
        question["filter"] = json!(filter);
    }
    RequestForm::Query(question.as_object().unwrap().clone())
}

/// As [`query`], with the list `filters`.
fn listed(filters: &[&str]) -> RequestForm {
    let RequestForm::Query(mut question) = query(None) else {
        unreachable!("`query` gives the wide-table form")
    };
    question.insert("filters".to_owned(), json!(filters));
    RequestForm::Query(question)
}

/// The question whose filter has an entry of a field that is not personal and one of a field that
/// is.
const MIXED: &str = "customers.zone = 'North' AND customers.email LIKE '%@example.org'";

fn sql(text: &str) -> RequestForm {
    RequestForm::Sql(text.to_owned().try_into().unwrap())
}

fn entry(fields: &[&str], operator: &str, values: Vec<FilterValue>, inlined: bool) -> AskedFilter {
    AskedFilter {
        fields: fields.iter().map(|field| (*field).to_owned()).collect(),
        operator: operator.to_owned(),
        values,
        inlined,
    }
}

#[test]
fn aud_4_11_aud_4_12_test_case_12_two_entries_in_order_the_personal_one_masked() {
    let filters = asked_filters(&query(Some(
        "customers.zone = 'North' AND customers.email LIKE '%@example.org'",
    )));
    assert_eq!(
        filters,
        vec![
            entry(
                &["CUSTOMERS.ZONE"],
                "=",
                vec![FilterValue::Bound(json!("North"))],
                false
            ),
            entry(
                &["CUSTOMERS.EMAIL"],
                "LIKE",
                vec![FilterValue::Masked],
                false
            ),
        ]
    );
}

#[test]
fn aud_4_12_test_case_13_a_function_of_a_personal_and_a_non_personal_field_masks_every_value() {
    let filters = asked_filters(&query(Some(
        "COALESCE(customers.email, customers.zone) IN ('a', 'b')",
    )));
    assert_eq!(
        filters,
        vec![entry(
            &["CUSTOMERS.EMAIL", "CUSTOMERS.ZONE"],
            "IN",
            vec![FilterValue::Masked, FilterValue::Masked],
            false
        )]
    );
}

#[test]
fn aud_4_11_test_case_14_no_filter_gives_no_entry_and_the_sql_form_gives_the_same_entries() {
    assert_eq!(asked_filters(&query(None)), Vec::new());
    let filter = "customers.zone = 'North' AND customers.email LIKE '%@example.org'";
    let from_query = asked_filters(&query(Some(filter)));
    let from_sql = asked_filters(&sql(
        "SELECT zone, AGG(customer_count) AS customer_count FROM crm.customers \
         WHERE zone = 'North' AND email LIKE '%@example.org' GROUP BY ALL",
    ));
    assert_eq!(from_sql, from_query);
    assert_eq!(
        asked_filters(&sql(
            "SELECT zone, AGG(customer_count) AS customer_count FROM crm.customers GROUP BY ALL"
        )),
        Vec::new()
    );
}

#[test]
fn aud_4_11_test_case_15_an_inlined_literal_has_no_value() {
    let filters = asked_filters(&query(Some("customers.zone = NULL")));
    assert_eq!(
        filters,
        vec![entry(&["CUSTOMERS.ZONE"], "=", Vec::new(), true)]
    );
}

#[test]
fn aud_4_1_test_case_1_a_filter_over_a_personal_field_is_masked() {
    let filters = asked_filters(&query(Some("customers.email = 'ana@example.org'")));
    assert_eq!(
        filters,
        vec![entry(
            &["CUSTOMERS.EMAIL"],
            "=",
            vec![FilterValue::Masked],
            false
        )]
    );
}

#[test]
fn aud_4_2_the_fields_operator_and_inlined_of_a_masked_entry_are_written() {
    let filters = asked_filters(&query(Some(
        "customers.email BETWEEN 'a' AND 'b' OR customers.score > 3",
    )));
    assert_eq!(
        filters,
        vec![
            entry(
                &["CUSTOMERS.EMAIL"],
                "BETWEEN",
                vec![FilterValue::Masked, FilterValue::Masked],
                false
            ),
            entry(
                &["CUSTOMERS.SCORE"],
                ">",
                vec![FilterValue::Bound(json!(3))],
                false
            ),
        ]
    );
}

#[test]
fn rcp_6_5a_a_value_tied_to_a_field_that_is_not_personal_is_shown() {
    let values = detail_values(&query(Some("customers.zone = 'North'")));
    assert_eq!(values, vec![Some(json!("North"))]);
}

#[test]
fn rcp_6_5a_a_value_tied_to_a_personal_field_is_masked() {
    let values = detail_values(&query(Some(
        "customers.zone = 'North' AND customers.email LIKE '%@example.org'",
    )));
    assert_eq!(values, vec![Some(json!("North")), None]);
    let values = detail_values(&query(Some("customers.email = 'ana@example.org'")));
    assert_eq!(values, vec![None]);
}

#[test]
fn rdm_5_3_filters_of_one_entry_ask_and_mask_what_filter_does() {
    let (deprecated, list) = (query(Some(MIXED)), listed(&[MIXED]));
    let asked = asked_filters(&list);
    assert_eq!(asked, asked_filters(&deprecated));
    assert_eq!(
        asked[0].values,
        vec![FilterValue::Bound(json!("North"))],
        "the first entry is not masked"
    );
    assert_eq!(asked[1].values, vec![FilterValue::Masked]);
    assert_eq!(detail_values(&list), vec![Some(json!("North")), None]);
    let key = |question: &RequestForm| {
        compiled(question, |_, _, plan| {
            (plan.facts.cache_key.clone(), plan.facts.plan_hash.clone())
        })
    };
    assert_eq!(key(&list), key(&deprecated), "they share a result");
    assert_eq!(asked_filters(&listed(&[])), Vec::new());
}

#[test]
fn rdm_5_3_two_filters_are_the_error_of_the_compiler() {
    let two = listed(&["customers.zone = 'North'", "customers.score > 3"]);
    let refused = compile(&two, |_, _, plan| plan.unwrap_err());
    let CompileFailure::Rejected { diagnostics, .. } = refused else {
        panic!("{refused:?} is not of the compiler");
    };
    let found: Vec<_> = diagnostics
        .iter()
        .map(|found| (found.code.as_str(), found.location.as_deref()))
        .collect();
    assert_eq!(
        found,
        [("E_DEFERRED_MULTIPLE_FILTERS", Some("/query/filters/1"))]
    );
}

#[test]
fn rdm_5_3_the_warning_of_filter_arrives_and_its_removal_breaks_nothing() {
    let warnings =
        |question: &RequestForm| compiled(question, |_, _, plan| plan.facts.warnings.clone());
    assert_eq!(warnings(&query(Some(MIXED))), ["WQRY-02"]);
    assert_eq!(warnings(&listed(&[MIXED])), [""; 0]);
    // The detail reads the plan again from its document, whose warning has the new member.
    let detail = detail(&query(Some(MIXED)));
    assert_eq!(detail.warnings[0]["code"], "WQRY-02");
    assert_eq!(detail.warnings[0]["removal"], "2.0.0");
    // So has the warning of a question that does not compile.
    let absent = query(Some("customers.absent = 1"));
    let refused = compile(&absent, |_, _, plan| plan.unwrap_err());
    let CompileFailure::Rejected { warnings, .. } = refused else {
        panic!("{refused:?} is not of the compiler");
    };
    assert_eq!(warnings, ["WQRY-02"]);
}
