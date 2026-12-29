//! The SQL form of Menura 1.8.0 through the real compiler: common table expressions, subqueries,
//! `HAVING`, set operators, `DISTINCT`, window functions, `USING` and questions without `AGG`.
//! What Accipiter records, masks and permits is that of the whole question, at any depth
//! (AUD-4.5 to AUD-4.12, RCP-6.5a, REC-6.1). The model and its data are invented.

#![cfg(test)]

mod new_questions;

use accipiter_ports::{CompileFailure, FilterValue};
use new_questions::{Compiled, refused, sql, sql_without_stores};
use serde_json::{Value, json};

/// The personal value that every question of [`PERSONAL`] compares with the personal column.
const ADDRESS: &str = "ana@example.org";

/// One question or more for each new form. Each compares `email`, which is personal, with
/// [`ADDRESS`], at the depth that its name says.
const PERSONAL: [(&str, &str); 22] = [
    (
        "a common table expression",
        "WITH c AS (SELECT zone, score FROM crm.customers WHERE email = 'ana@example.org') \
         SELECT zone, COUNT(*) AS n FROM c WHERE score > 3 GROUP BY zone",
    ),
    (
        "a common table expression that carries a metric",
        "WITH c AS (SELECT zone, email AS e, total_score AS m FROM crm.customers) \
         SELECT zone, AGG(m) AS t FROM c WHERE e = 'ana@example.org' AND zone = 'North' \
         GROUP BY zone",
    ),
    (
        "a chain of common table expressions",
        "WITH a AS (SELECT zone, email AS x FROM crm.customers), \
         b AS (SELECT zone, x AS y FROM a WHERE x = 'ana@example.org') \
         SELECT zone FROM b WHERE zone = 'North'",
    ),
    (
        "a derived table",
        "SELECT t.zone, t.n FROM (SELECT zone, COUNT(*) AS n FROM crm.customers \
         WHERE email = 'ana@example.org' GROUP BY zone) AS t WHERE t.zone = 'North'",
    ),
    (
        "a derived table that renames the column",
        "SELECT t.zone FROM (SELECT email AS zone FROM crm.customers) AS t \
         WHERE t.zone = 'ana@example.org'",
    ),
    (
        "a derived table with the names of a dataset and of a field that is not personal",
        "SELECT customers.zone FROM (SELECT email AS zone FROM crm.customers) AS customers \
         WHERE customers.zone = 'ana@example.org'",
    ),
    (
        "a relation that carries a metric, with the names of a dataset and of a field",
        "WITH stores AS (SELECT email AS city, total_score AS m FROM crm.customers) \
         SELECT AGG(m) AS t FROM stores WHERE city = 'ana@example.org'",
    ),
    (
        "a join to a derived table",
        "SELECT c.zone FROM crm.customers AS c JOIN (SELECT customer_id AS i, email AS e \
         FROM crm.customers) AS t ON c.customer_id = t.i \
         WHERE c.zone = 'North' AND t.e = 'ana@example.org'",
    ),
    (
        "a scalar subquery of WHERE",
        "SELECT zone FROM crm.customers WHERE score > (SELECT AVG(score) AS a \
         FROM crm.customers WHERE email = 'ana@example.org') AND zone = 'North'",
    ),
    (
        "a scalar subquery of SELECT",
        "SELECT zone, (SELECT AGG(total_score) AS s FROM crm.customers \
         WHERE email = 'ana@example.org') AS s FROM crm.customers WHERE zone = 'North'",
    ),
    (
        "a correlated scalar subquery",
        "SELECT o.zone, (SELECT COUNT(*) AS c FROM crm.customers AS i WHERE i.zone = o.zone \
         AND i.email = 'ana@example.org') AS n FROM crm.customers AS o WHERE o.zone = 'North'",
    ),
    (
        "HAVING over an ordinary aggregate",
        "SELECT zone, AGG(total_score) AS t FROM crm.customers WHERE zone = 'North' \
         GROUP BY zone HAVING MAX(email) = 'ana@example.org'",
    ),
    (
        "UNION",
        "SELECT zone FROM crm.customers WHERE zone = 'North' UNION \
         SELECT zone FROM crm.customers WHERE email = 'ana@example.org'",
    ),
    (
        "INTERSECT",
        "SELECT zone FROM crm.customers WHERE email = 'ana@example.org' INTERSECT \
         SELECT zone FROM crm.customers WHERE zone = 'North'",
    ),
    (
        "EXCEPT ALL",
        "SELECT zone FROM crm.customers WHERE zone = 'North' EXCEPT ALL \
         SELECT email FROM crm.customers WHERE email = 'ana@example.org'",
    ),
    (
        "DISTINCT",
        "SELECT DISTINCT zone FROM crm.customers WHERE email = 'ana@example.org'",
    ),
    (
        "a window function",
        "SELECT zone, RANK() OVER (PARTITION BY zone ORDER BY score) AS r FROM crm.customers \
         WHERE email = 'ana@example.org' AND zone = 'North'",
    ),
    (
        "a window function whose argument compares",
        "SELECT zone, SUM(CASE WHEN email = 'ana@example.org' THEN 1 ELSE 0 END) \
         OVER (PARTITION BY zone) AS r FROM crm.customers WHERE zone = 'North'",
    ),
    (
        "USING",
        "SELECT s.city, COUNT(*) AS n FROM crm.customers AS c JOIN crm.stores AS s \
         USING (store_id) WHERE c.email = 'ana@example.org' AND s.city = 'Lima' GROUP BY s.city",
    ),
    (
        "an unaggregated question",
        "SELECT zone, score FROM crm.customers WHERE email = 'ana@example.org' AND zone = 'North'",
    ),
    (
        "an ordinary aggregate that compares",
        "SELECT zone, COUNT(*) FILTER (WHERE email = 'ana@example.org') AS n \
         FROM crm.customers WHERE zone = 'North' GROUP BY zone",
    ),
    (
        "an item that compares",
        "SELECT CASE WHEN email = 'ana@example.org' THEN 1 ELSE 0 END AS own \
         FROM crm.customers WHERE zone = 'North'",
    ),
];

/// The values that `asked.filters` and the parameters of the detail show.
fn shown(compiled: &Compiled) -> Vec<Value> {
    let asked = compiled.filters.iter().flat_map(|filter| &filter.values);
    let asked = asked.filter_map(|value| match value {
        FilterValue::Bound(value) => Some(value.clone()),
        FilterValue::Masked => None,
    });
    let detail = compiled.detail.parameters.iter();
    asked
        .chain(detail.filter_map(|parameter| parameter.value.clone()))
        .collect()
}

/// Whether some column of the result reads `column` of `source`, by the lineage of the plan.
fn reads(compiled: &Compiled, source: &str, column: &str) -> bool {
    let read = json!({"source": source, "column": column});
    let entries = compiled.document["lineage"].as_array().unwrap().iter();
    let mut inputs = entries.flat_map(|entry| entry["physical_inputs"].as_array().unwrap());
    inputs.any(|input| *input == read)
}

#[test]
fn aud_4_5_aud_4_12_the_values_compared_with_a_personal_column_are_masked_at_any_depth() {
    for (form, question) in PERSONAL {
        let compiled = sql(question);
        let bound = compiled.document["parameters"].as_array().unwrap();
        assert!(
            bound.iter().any(|parameter| parameter["value"] == ADDRESS),
            "{form}: the address is a parameter"
        );
        assert!(reads(&compiled, "crm.customers", "email"), "{form}");
        let shown = shown(&compiled);
        assert!(!shown.contains(&json!(ADDRESS)), "{form}: {shown:?}");
        // Only what is compared with a field known not to be personal is shown.
        let known = [json!("North"), json!("Lima")];
        assert!(
            shown.iter().all(|value| known.contains(value)),
            "{form}: {shown:?}"
        );
    }
}

#[test]
fn aud_4_12_a_value_compared_with_a_field_that_is_not_personal_is_still_shown() {
    let unaggregated = sql("SELECT zone FROM crm.customers WHERE zone = 'North'");
    assert_eq!(shown(&unaggregated), [json!("North"), json!("North")]);
    let carried = sql(
        "WITH c AS (SELECT zone, email AS e, total_score AS m FROM crm.customers) \
         SELECT AGG(m) AS t FROM c WHERE e = 'ana@example.org' AND zone = 'North'",
    );
    let fields: Vec<_> = carried.filters.iter().map(|asked| &asked.fields).collect();
    assert_eq!(fields, [&["CUSTOMERS.EMAIL"], &["CUSTOMERS.ZONE"]]);
    assert_eq!(carried.filters[0].values, [FilterValue::Masked]);
    assert_eq!(
        carried.filters[1].values,
        [FilterValue::Bound(json!("North"))]
    );
}

#[test]
fn aud_4_9_what_cannot_be_determined_is_personal() {
    // The column of a nested query is no field of the model, whatever it reads.
    let nested = sql(
        "SELECT t.z FROM (SELECT DISTINCT zone AS z FROM crm.customers) AS t WHERE t.z = 'North'",
    );
    assert_eq!(nested.filters.len(), 1);
    assert_eq!(nested.filters[0].values, [FilterValue::Masked]);
    // The comparison is in no term of the plan, so nothing ties its value to a field.
    for untied in [
        "SELECT zone FROM crm.customers GROUP BY zone HAVING AGG(address_count) > 77",
        "SELECT zone FROM crm.customers GROUP BY zone HAVING AGG(total_score) > 77",
        "SELECT zone FROM crm.customers WHERE zone = 'North' UNION ALL \
         SELECT zone FROM crm.customers WHERE score > 77",
    ] {
        assert_eq!(shown(&sql(untied)), [Value::Null; 0], "{untied}");
    }
    // Nor is the column of a table that the manifest does not list.
    let joined = "SELECT c.zone FROM crm.customers AS c JOIN crm.stores AS s USING (store_id) \
                  WHERE s.city = 'Lima'";
    assert!(shown(&sql(joined)).contains(&json!("Lima")));
    assert_eq!(shown(&sql_without_stores(joined)), [Value::Null; 0]);
}

#[test]
fn rec_6_2_the_row_permissions_the_sources_and_the_ceiling_are_those_of_the_whole_question() {
    let flat = sql("SELECT zone, AGG(total_score) AS t FROM crm.customers GROUP BY zone");
    for (question, sources) in [
        (
            "SELECT city FROM crm.stores WHERE store_id > (SELECT MAX(score) AS m \
             FROM crm.customers)",
            &["crm.customers", "crm.stores"][..],
        ),
        (
            "SELECT s.city, t.n FROM crm.stores AS s JOIN (SELECT store_id AS i, COUNT(*) AS n \
             FROM crm.customers GROUP BY store_id) AS t ON s.store_id = t.i",
            &["crm.customers", "crm.stores"],
        ),
        (
            "SELECT city FROM crm.stores UNION ALL SELECT zone FROM crm.customers",
            &["crm.customers", "crm.stores"],
        ),
        // A relation read without any of its columns.
        (
            "SELECT zone FROM crm.customers WHERE score > (SELECT COUNT(*) AS n FROM crm.stores)",
            &["crm.customers", "crm.stores"],
        ),
        (
            "WITH c AS (SELECT zone, score FROM crm.customers) SELECT zone, MAX(score) AS m \
             FROM c GROUP BY zone",
            &["crm.customers"],
        ),
    ] {
        let compiled = sql(question);
        let facts = &compiled.plan.facts;
        let read: Vec<_> = facts.tables_read.iter().map(String::as_str).collect();
        assert_eq!(read, sources, "{question}");
        assert_eq!(facts.limits, flat.plan.facts.limits, "{question}");
        for entry in compiled.document["lineage"].as_array().unwrap() {
            assert_eq!(
                entry["security_policies"],
                json!(["CUSTOMERS.OWN_ZONE"]),
                "{question}"
            );
        }
        let bound = compiled.document["parameters"].as_array().unwrap();
        let attribute = bound.iter().any(|parameter| parameter["value"] == "West");
        assert!(attribute, "{question}: the zone of the reader is bound");
    }
}

#[test]
fn rec_6_4_a_hidden_element_answers_as_an_absent_one_at_any_depth() {
    for question in [
        "WITH c AS (SELECT {} AS x FROM crm.customers) SELECT zone FROM crm.customers",
        "SELECT t.x FROM (SELECT {} AS x FROM crm.customers) AS t",
        "SELECT zone FROM crm.customers WHERE score > (SELECT MAX({}) AS m FROM crm.customers)",
        "SELECT zone FROM crm.customers GROUP BY zone HAVING MAX({}) > 1",
        "SELECT zone FROM crm.customers UNION SELECT {} FROM crm.customers",
        "SELECT zone, RANK() OVER (ORDER BY {}) AS r FROM crm.customers",
        "SELECT DISTINCT {} FROM crm.customers",
    ] {
        let [hidden, absent] = ["secret", "absent"].map(|name| {
            let failure = refused(&question.replace("{}", name));
            let CompileFailure::Rejected { diagnostics, .. } = failure else {
                panic!("{question}: {failure:?} is not of the compiler");
            };
            assert_eq!(diagnostics[0].code, "E_NAME_NOT_FOUND", "{question}");
            format!("{diagnostics:?}").replace(name, "")
        });
        assert_eq!(hidden, absent, "{question}");
    }
}

/// Asserts, of each question, the metrics and the dimensions that `asked` lists. No column of the
/// SQL form has the meaning of an element.
fn assert_asked(questions: &[(&str, &str, &str)]) {
    for (question, metrics, dimensions) in questions {
        let facts = sql(question).plan.facts;
        for column in &facts.columns {
            let meaning = (&*column.label, &*column.description);
            assert_eq!(meaning, ("", ""), "{question}");
        }
        let asked = (facts.metrics.join(" "), facts.dimensions.join(" "));
        let expected = ((*metrics).to_owned(), (*dimensions).to_owned());
        assert_eq!(asked, expected, "{question}");
    }
}

#[test]
fn rcp_2_6a_aud_3_1b_a_column_that_reads_more_than_an_element_does_not_show_it() {
    assert_asked(&[
        // The metric does not read the field beside it.
        (
            "SELECT AGG(total_score) + MAX(store_id) AS x FROM crm.customers",
            "",
            "x",
        ),
        (
            "SELECT CONCAT(CAST(t.s AS VARCHAR), t.e) AS x FROM (SELECT AGG(total_score) AS s, \
             email AS e FROM crm.customers GROUP BY email) AS t",
            "",
            "x",
        ),
        (
            "SELECT AGG(total_score) AS x FROM crm.customers HAVING COUNT(DISTINCT email) > 3",
            "",
            "x",
        ),
        (
            "SELECT zone AS x FROM crm.customers UNION SELECT email FROM crm.customers",
            "",
            "x",
        ),
        ("SELECT COUNT(*) AS n FROM crm.customers", "n", ""),
    ]);
}

#[test]
fn rcp_2_6a_aud_3_1b_an_element_that_accounts_for_its_column_is_in_the_list_of_its_kind() {
    assert_asked(&[
        (
            "SELECT AVG(t.s) AS a FROM (SELECT AGG(total_score) AS s, zone AS z \
             FROM crm.customers GROUP BY zone) AS t",
            "TOTAL_SCORE",
            "",
        ),
        (
            "SELECT t.s FROM (SELECT AGG(total_score) AS s FROM crm.customers) AS t",
            "TOTAL_SCORE",
            "",
        ),
        (
            "SELECT zone, COUNT(DISTINCT email) AS n FROM crm.customers GROUP BY zone",
            "",
            "CUSTOMERS.ZONE CUSTOMERS.EMAIL",
        ),
        (
            "SELECT zone AS a, RANK() OVER (ORDER BY AGG(total_score)) AS r FROM crm.customers \
             GROUP BY zone",
            "TOTAL_SCORE",
            "CUSTOMERS.ZONE",
        ),
        (
            "WITH c AS (SELECT email AS zone FROM crm.customers) SELECT DISTINCT zone FROM c",
            "",
            "CUSTOMERS.EMAIL",
        ),
    ]);
}
