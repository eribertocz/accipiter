//! The rows of a result against the CSV file of a case, as Menura compares them (CFS-3.4): NULLs
//! are equal, decimals are compared exactly and floats within the tolerance of the case.

use serde_json::Value;

use crate::case::Rows;

/// The type of a column of floats in a result.
const FLOAT: &str = "float";

/// How the rows of `document`, a result, differ from `expected`.
#[must_use]
pub fn differences(expected: &Rows, document: &Value) -> Vec<String> {
    let Some((columns, rows)) = result(document) else {
        return vec!["rows: the answer has none".to_owned()];
    };
    let names = columns.iter().map(|(name, _)| *name);
    if !names.eq(expected.columns.iter().map(String::as_str)) {
        return vec!["rows: the columns are not those of the file".to_owned()];
    }
    if rows.len() != expected.rows.len() {
        let (found, expected) = (rows.len(), expected.rows.len());
        return vec![format!("rows: {found} instead of {expected}")];
    }
    let is_row = |expected_row: &[Option<String>], row: &[Value]| {
        let cells = expected_row.iter().zip(row).zip(&columns);
        row.len() == columns.len()
            && cells.into_iter().all(|((expected_cell, cell), (_, kind))| {
                is_cell(expected_cell.as_deref(), cell, kind, expected.tolerance)
            })
    };
    let mut left: Vec<&[Value]> = rows;
    let mut found = Vec::new();
    for (index, row) in expected.rows.iter().enumerate() {
        let mut candidates = left.iter();
        let at = if expected.is_exact {
            candidates
                .next()
                .filter(|other| is_row(row, other))
                .map(|_| 0)
        } else {
            candidates.position(|other| is_row(row, other))
        };
        if at.is_none() {
            found.push(format!("rows: row {} of the file is not there", index + 1));
        }
        // In the exact order, each row of the file is compared with the one at its place.
        if let Some(at) = at.or(expected.is_exact.then_some(0)) {
            left.remove(at);
        }
    }
    found
}

/// The columns, each with its name and its type, and the rows of a result.
type Table<'a> = (Vec<(&'a str, &'a str)>, Vec<&'a [Value]>);

/// The columns of `document`, each with its name and its type, and its rows.
fn result(document: &Value) -> Option<Table<'_>> {
    let columns = document.get("columns")?.as_array()?.iter();
    let columns = columns.map(|column| {
        let text = |name| column.get(name)?.as_str();
        Some((text("name")?, text("type")?))
    });
    let rows = document.get("rows")?.as_array()?.iter();
    let rows = rows.map(|row| row.as_array().map(Vec::as_slice));
    Some((
        columns.collect::<Option<_>>()?,
        rows.collect::<Option<_>>()?,
    ))
}

/// Whether `cell`, of a column of the type `kind`, is `expected`.
fn is_cell(expected: Option<&str>, cell: &Value, kind: &str, tolerance: f64) -> bool {
    let Some(expected) = expected else {
        return cell.is_null();
    };
    let found = match cell {
        Value::Null | Value::Array(_) | Value::Object(_) => return false,
        Value::String(text) => text.clone(),
        Value::Bool(_) | Value::Number(_) => cell.to_string(),
    };
    if expected == found {
        return true;
    }
    if kind == FLOAT {
        let numbers = (expected.parse::<f64>(), found.parse::<f64>());
        return matches!(numbers, (Ok(expected), Ok(found))
            if (expected - found).abs() <= tolerance);
    }
    kind == "decimal" && shortest(expected) == shortest(&found)
}

/// The decimal `text` without the zeros at the end of its fraction, which do not change it.
fn shortest(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// No difference.
    const NONE: [&str; 0] = [];

    fn expected(rows: &[[Option<&str>; 2]], is_exact: bool) -> Rows {
        let row = |row: &[Option<&str>; 2]| row.map(|cell| cell.map(str::to_owned)).to_vec();
        Rows {
            columns: vec!["a".to_owned(), "b".to_owned()],
            rows: rows.iter().map(row).collect(),
            is_exact,
            tolerance: 0.01,
        }
    }

    fn result(types: [&str; 2], rows: &Value) -> Value {
        json!({"columns": [{"name": "a", "type": types[0]}, {"name": "b", "type": types[1]}],
               "rows": rows})
    }

    #[test]
    fn cfs_3_4_the_order_counts_only_when_the_case_says_exact() {
        let found = result(["text", "integer"], &json!([["x", 1], ["y", null]]));
        let in_order = [[Some("x"), Some("1")], [Some("y"), None]];
        let in_another = [[Some("y"), None], [Some("x"), Some("1")]];
        assert_eq!(differences(&expected(&in_order, true), &found), NONE);
        assert_eq!(differences(&expected(&in_another, false), &found), NONE);
        assert_eq!(differences(&expected(&in_another, true), &found).len(), 2);
    }

    #[test]
    fn cfs_3_4_a_row_matches_once_and_null_is_no_empty_text() {
        let found = result(["text", "integer"], &json!([["x", 1], ["x", 2]]));
        let twice = [[Some("x"), Some("1")], [Some("x"), Some("1")]];
        let missing = ["rows: row 2 of the file is not there"];
        assert_eq!(differences(&expected(&twice, false), &found), missing);
        let found = result(["text", "integer"], &json!([["", 1]]));
        assert_ne!(
            differences(&expected(&[[None, Some("1")]], false), &found),
            NONE
        );
    }

    #[test]
    fn cfs_3_4_decimals_are_exact_and_floats_within_the_tolerance() {
        let found = result(["decimal", "float"], &json!([["10.50", 1.001]]));
        assert_eq!(
            differences(&expected(&[[Some("10.5"), Some("1")]], false), &found),
            NONE
        );
        assert_ne!(
            differences(&expected(&[[Some("10.51"), Some("1")]], false), &found),
            NONE
        );
        assert_ne!(
            differences(&expected(&[[Some("10.5"), Some("1.1")]], false), &found),
            NONE
        );
    }

    #[test]
    fn cfs_3_4_another_column_or_number_of_rows_is_a_difference() {
        let found = result(["text", "text"], &json!([["x", "y"]]));
        let none = differences(&expected(&[], false), &found);
        assert_eq!(none, ["rows: 1 instead of 0"]);
        let mut renamed = expected(&[[Some("x"), Some("y")]], false);
        renamed.columns[1] = "c".to_owned();
        assert_eq!(differences(&renamed, &found).len(), 1);
        assert_eq!(
            differences(&renamed, &json!({})),
            ["rows: the answer has none"]
        );
    }
}
