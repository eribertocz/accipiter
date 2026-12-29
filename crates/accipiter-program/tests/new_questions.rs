//! The questions that Menura 1.8.0 adds, through the real doors of a replica (see
//! `isolation_support`): the subtotals of `grouping_sets` and the SQL of several levels. The API
//! door and the tool `query` of the MCP door answer the same, a row that the user does not see
//! counts at no level, and the receipt and the audit log name the elements of the model alone.

#![cfg(test)]

mod cache_support;
mod common;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::time::Duration;

use accipiter_contracts::base64;
use cache_support::READER;
use common::stored_files;
use isolation_support::Replica;
use isolation_support::exchanges::{Call, send};
use isolation_support::lake::ISOLATION;
use serde_json::{Value, json};

/// The question of the total by region with its subtotal, whose column is `level`.
fn subtotals(metric: &Value) -> Value {
    let sets = json!({"sets": [["region"], []], "output": "level"});
    json!({"query": {
        "dimensions": ["orders.region"],
        "metrics": [metric],
        "nonportable_extensions": [{"vendor_name": "MENURA",
            "data": {"namespace": "menura", "version": 1, "grouping_sets": sets}}],
    }})
}

/// SQL of several levels, with the rows that a user of NORTH gets of it.
fn nested() -> [(&'static str, Value); 9] {
    [
        (
            "WITH o AS (SELECT amount FROM isolation.orders) SELECT SUM(amount) AS t FROM o",
            json!([[150]]),
        ),
        (
            "SELECT MAX(t) AS m FROM (SELECT region, SUM(amount) AS t FROM isolation.orders \
             GROUP BY region) AS s",
            json!([[150]]),
        ),
        (
            "SELECT order_id FROM isolation.orders \
             WHERE amount = (SELECT MAX(amount) FROM isolation.orders)",
            json!([[1]]),
        ),
        (
            "SELECT DISTINCT region FROM isolation.orders",
            json!([["NORTH"]]),
        ),
        (
            "SELECT region, AGG(total_amount) AS t FROM isolation.orders GROUP BY region \
             HAVING AGG(total_amount) > 0",
            json!([["NORTH", 150]]),
        ),
        (
            "SELECT region FROM isolation.orders UNION SELECT region FROM isolation.orders",
            json!([["NORTH"]]),
        ),
        (
            "SELECT order_id, RANK() OVER (ORDER BY amount DESC) AS place \
             FROM isolation.orders ORDER BY place",
            json!([[1, 1], [2, 2]]),
        ),
        (
            "SELECT COUNT(*) AS n FROM isolation.orders AS a \
             JOIN isolation.orders AS b USING (order_id)",
            json!([[2]]),
        ),
        (
            "SELECT region, SUM(amount) AS t FROM isolation.orders GROUP BY ROLLUP (region)",
            json!([["NORTH", 150], [null, 150]]),
        ),
    ]
}

/// A reader of NORTH at both doors.
struct User<'a> {
    replica: &'a Replica,
    api: String,
    mcp: String,
}

impl<'a> User<'a> {
    fn new(replica: &'a Replica) -> Self {
        let identity = json!({"subject": "reader-1", "scopes": READER, "roles": ["analyst"],
                              "attributes": {"region": "NORTH"}});
        Self {
            replica,
            api: replica.token("reader-1", &READER, "NORTH"),
            mcp: replica.mcp_token(&identity),
        }
    }

    /// What the API door answers to `question`.
    fn api(&self, question: &Value) -> Value {
        let mut body = question.clone();
        body["contract"] = json!("accipiter.request");
        body["contract_version"] = json!("1.0.0");
        body["result_format"] = json!("json");
        let body = body.to_string();
        let call = Call::new("POST", "/v1/query", Some(&self.api)).with_body(&body);
        self.replica.send(&call).json()
    }

    /// What the tool `query` of the MCP door answers to `question`.
    fn tool(&self, question: &Value) -> Value {
        let body = json!({"id": 1, "jsonrpc": "2.0", "method": "tools/call", "params": {
            "name": "query", "arguments": question, "_meta": {
                "io.modelcontextprotocol/clientCapabilities": {},
                "io.modelcontextprotocol/protocolVersion": "2026-07-28"}}});
        let body = body.to_string();
        let mut call = Call::new("POST", "/mcp", Some(&self.mcp)).with_body(&body);
        let others = [
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "query"),
        ];
        call.others = &others;
        send(self.replica.mcp, &call).json()["result"]["structuredContent"].clone()
    }
}

/// The replica of `test`, with the lanes of both doors.
fn replica(test: &str) -> Option<Replica> {
    let settings = lanes_support::settings(&["screen", "agents"], Duration::from_secs(30));
    lanes_support::replica_over(test, &settings, &ISOLATION).map(|(replica, _)| replica)
}

/// The rows that both doors give to `question`, with the columns that the receipt states and what
/// the audit log keeps as asked, which are the same at both.
fn answered(user: &User<'_>, question: &Value) -> (Value, Value, Value) {
    let answers = [user.api(question), user.tool(question)].map(|answer| {
        assert!(answer["rows"].is_array(), "{question}: {answer}");
        let receipt = answer["receipt"].as_str().unwrap().split('.').nth(1);
        let receipt = base64::decode_url(receipt.unwrap()).unwrap();
        let receipt: Value = serde_json::from_slice(&receipt).unwrap();
        let asked = asked(user.replica, answer["request_id"].as_str().unwrap());
        (answer["rows"].clone(), receipt["columns"].clone(), asked)
    });
    let [by_api, by_tool] = answers;
    assert_eq!(by_tool, by_api, "{question}");
    by_api
}

/// What the start record of the request `id` says was asked.
fn asked(replica: &Replica, id: &str) -> Value {
    let files = stored_files(&replica.root).into_iter();
    let mut records = files
        .filter_map(|(_, bytes)| serde_json::from_slice::<Vec<Value>>(&bytes).ok())
        .flatten()
        .filter(|record| record["request_id"] == id && record["phase"] == "start");
    records.next().unwrap()["asked"].clone()
}

#[test]
fn mcp_3_8_rcp_2_6a_aud_3_1b_subtotals_arrive_at_both_doors_without_an_element() {
    let Some(replica) = replica("subtotals") else {
        return;
    };
    let user = User::new(&replica);
    let aliased = json!({"metric": "total_amount", "alias": "total"});
    for (metric, name) in [(json!("total_amount"), "total_amount"), (aliased, "total")] {
        let (rows, columns, asked) = answered(&user, &subtotals(&metric));
        let mut rows = rows.as_array().unwrap().clone();
        rows.sort_by_key(|row| row[2].as_i64());
        // The subtotal counts the orders of NORTH alone.
        assert_eq!(rows, [json!(["NORTH", 150, 0]), json!([null, 150, 1])]);
        assert_eq!(
            columns,
            json!([
                {"name": "region", "label": "Region", "description": "The region of the order"},
                {"name": name, "label": "", "description": "The sum of the order amounts"},
                {"name": "level", "label": "", "description": ""},
            ])
        );
        assert_eq!(asked["dimensions"], json!(["ORDERS.REGION"]));
        assert_eq!(asked["metrics"], json!(["TOTAL_AMOUNT"]));
    }
}

#[test]
fn mcp_3_8_rec_6_2_sql_of_several_levels_counts_no_row_of_another_region() {
    let Some(replica) = replica("nested-sql") else {
        return;
    };
    let user = User::new(&replica);
    for (text, expected) in nested() {
        let (rows, _, asked) = answered(&user, &json!({"sql": text}));
        let mut rows = rows.as_array().unwrap().clone();
        // The subtotal of ROLLUP, whose region is null, goes last.
        rows.sort_by_key(|row| row[0].is_null());
        assert_eq!(json!(rows), expected, "{text}");
        assert_eq!(asked["form"], "sql");
    }
}

#[test]
fn mcp_3_8_a_table_that_the_user_does_not_see_does_not_exist_at_any_level() {
    let Some(replica) = replica("nested-hidden") else {
        return;
    };
    let user = User::new(&replica);
    for text in [
        "WITH s AS (SELECT quantity FROM isolation.TABLE) SELECT quantity FROM s",
        "SELECT order_id FROM isolation.orders \
         WHERE amount > (SELECT MAX(quantity) FROM isolation.TABLE)",
        "SELECT order_id FROM isolation.orders UNION SELECT quantity FROM isolation.TABLE",
    ] {
        let ask = |table: &str| {
            let question = json!({"sql": text.replace("TABLE", table)});
            [user.api(&question), user.tool(&question)].map(|answer| {
                assert_eq!(answer["code"], "E_NAME_NOT_FOUND", "{answer}");
                answer["message"].as_str().unwrap().replace(table, "TABLE")
            })
        };
        assert_eq!(ask("stock"), ask("nothing"), "{text}");
    }
}
