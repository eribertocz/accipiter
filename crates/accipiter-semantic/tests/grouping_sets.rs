//! The subtotals of Menura 1.8.0 (`grouping_sets`, Menura QRY-4.7) through the real compiler:
//! their column shows no element of the model (RCP-2.6a, AUD-3.1b). The model is invented.

#![cfg(test)]

mod new_questions;

use new_questions::{Compiled, grouped, sql};
use serde_json::json;

/// The name, the label and the description of the column at `position`.
fn column(compiled: &Compiled, position: usize) -> (&str, &str, &str) {
    let column = &compiled.plan.facts.columns[position];
    (&column.name, &column.label, &column.description)
}

#[test]
fn rcp_2_6a_aud_3_1b_the_column_of_the_subtotals_has_no_element() {
    let metric = json!({"metric": "total_score", "alias": "score"});
    for metrics in [json!([metric]), json!(["total_score"])] {
        // The name of the column may be that of an element that the user sees, or does not.
        for output in ["level", "address_count", "ADDRESS_COUNT", "secret_total"] {
            let sets = json!({"sets": [["zone"], []], "output": output});
            let compiled = grouped(&json!(["customers.zone"]), &metrics, &sets);
            let facts = &compiled.plan.facts;
            assert_eq!(facts.dimensions, ["CUSTOMERS.ZONE"], "{output}");
            assert_eq!(facts.metrics, ["TOTAL_SCORE"], "{output}");
            assert_eq!(facts.result_schema.len(), 3);
            assert_eq!(
                column(&compiled, 0),
                ("zone", "Zone", "The zone of the customer")
            );
            assert_eq!(column(&compiled, 1).2, "The sum of the scores");
            assert_eq!(column(&compiled, 2), (output, "", ""));
        }
    }
}

#[test]
fn rcp_2_6a_the_grouping_item_of_the_sql_form_has_no_element() {
    let compiled = sql(
        "SELECT zone, AGG(total_score) AS t, GROUPING(zone) AS level FROM crm.customers \
         WHERE email = 'ana@example.org' GROUP BY ROLLUP (zone)",
    );
    let facts = &compiled.plan.facts;
    assert_eq!(facts.dimensions, ["CUSTOMERS.ZONE"]);
    // In the SQL form a column without an element is written with its own name (AUD-3.1b).
    assert_eq!(facts.metrics, ["TOTAL_SCORE", "level"]);
    assert_eq!(column(&compiled, 2), ("level", "", ""));
}
