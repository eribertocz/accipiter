//! The CSV files of expected rows (CFS-3.4): RFC 4180, in UTF-8.

/// A field: `None` is an empty one without quotes, which the rows of a case read as NULL.
pub type Field = Option<String>;

/// The records of `text`, each with its fields; `None` when a quote is out of its place.
#[must_use]
pub fn records(text: &str) -> Option<Vec<Vec<Field>>> {
    let mut records = Vec::new();
    let mut fields = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (field, after) = field(rest)?;
        fields.push(field);
        if let Some(next) = after.strip_prefix(',') {
            rest = next;
            if rest.is_empty() {
                fields.push(None);
            }
            continue;
        }
        records.push(std::mem::take(&mut fields));
        rest = after
            .strip_prefix("\r\n")
            .or_else(|| after.strip_prefix('\n'))
            .unwrap_or(after);
    }
    if !fields.is_empty() {
        records.push(fields);
    }
    Some(records)
}

/// The field at the start of `text` and what follows it: a comma, the end of the line or nothing.
fn field(text: &str) -> Option<(Field, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.find([',', '\n']).unwrap_or(text.len());
        let (field, _) = text.split_at(end);
        let field = field.strip_suffix('\r').unwrap_or(field);
        let (_, after) = text.split_at(field.len());
        let is_plain = !field.contains(['"', '\r']);
        let field = (!field.is_empty()).then(|| field.to_owned());
        return is_plain.then_some((field, after));
    };
    let mut field = String::new();
    let mut rest = quoted;
    loop {
        let (part, after) = rest.split_once('"')?;
        field.push_str(part);
        let Some(next) = after.strip_prefix('"') else {
            let ends = after.is_empty() || after.starts_with([',', '\n', '\r']);
            return ends.then_some((Some(field), after));
        };
        field.push('"');
        rest = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The records of `text`, with NULL written as `-`.
    fn read(text: &str) -> Option<Vec<Vec<String>>> {
        let written = |field: Field| field.unwrap_or_else(|| "-".to_owned());
        let record = |fields: Vec<Field>| fields.into_iter().map(written).collect();
        Some(records(text)?.into_iter().map(record).collect())
    }

    #[test]
    fn cfs_3_4_a_csv_file_is_read_as_rfc_4180_writes_it() {
        let read = |text| read(text).unwrap();
        assert_eq!(read("a,b\r\n1,2\r\n"), [["a", "b"], ["1", "2"]]);
        assert_eq!(read("a,b\n1,2"), [["a", "b"], ["1", "2"]]);
        assert_eq!(read("\"a,\"\"b\"\"\nc\",d\n"), [["a,\"b\"\nc", "d"]]);
        assert_eq!(read(""), Vec::<Vec<String>>::new());
    }

    #[test]
    fn cfs_3_4_an_empty_field_is_null_and_one_with_quotes_is_an_empty_text() {
        assert_eq!(read(",\"\",\n").unwrap(), [["-", "", "-"]]);
        assert_eq!(read("x,").unwrap(), [["x", "-"]]);
    }

    #[test]
    fn cfs_3_4_a_quote_out_of_its_place_is_no_csv() {
        for text in ["a\"b,c\n", "\"a\"b,c\n", "\"a,b\n"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
