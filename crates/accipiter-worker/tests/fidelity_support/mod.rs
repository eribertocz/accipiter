//! The comparison of a result with the `rows` file of a Menura case (Menura CS-2.4, CS-2.4a):
//! RFC 4180 CSV, an empty unquoted field is NULL, integers and decimals compared as exact
//! numbers, floats within the case's relative tolerance or exactly, dates as `YYYY-MM-DD`,
//! timestamps in CON-4 form, and the rows in order or as a multiset.

use arrow::array::{
    Array, ArrayRef, BooleanArray, Date32Array, Decimal128Array, Decimal256Array, Float32Array,
    Float64Array, Int8Array, Int16Array, Int32Array, Int64Array, RecordBatch, StringArray,
    TimestampMicrosecondArray,
};
use arrow::datatypes::{DataType, TimeUnit};

/// One value, in the form it is compared in.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub enum Cell {
    Null,
    Exact(String),
    Float(f64),
    Text(String),
}

/// The fields of each line of the CSV `text`; `None` is an empty unquoted field.
pub fn csv(text: &str) -> Vec<Vec<Option<String>>> {
    let mut reader = Reader::default();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if reader.in_quotes {
            if character != '"' {
                reader.field.push(character);
            } else if characters.peek() == Some(&'"') {
                characters.next();
                reader.field.push('"');
            } else {
                reader.in_quotes = false;
            }
            continue;
        }
        match character {
            '"' => (reader.quoted, reader.in_quotes) = (true, true),
            ',' => reader.end_field(),
            '\r' => {}
            '\n' => reader.end_line(),
            _ => reader.field.push(character),
        }
    }
    if !reader.field.is_empty() || reader.quoted || !reader.fields.is_empty() {
        reader.end_line();
    }
    reader.lines
}

#[derive(Default)]
struct Reader {
    lines: Vec<Vec<Option<String>>>,
    fields: Vec<Option<String>>,
    field: String,
    quoted: bool,
    in_quotes: bool,
}

impl Reader {
    fn end_field(&mut self) {
        let value = std::mem::take(&mut self.field);
        let quoted = std::mem::replace(&mut self.quoted, false);
        self.fields.push(if value.is_empty() && !quoted {
            None
        } else {
            Some(value)
        });
    }

    fn end_line(&mut self) {
        self.end_field();
        self.lines.push(std::mem::take(&mut self.fields));
    }
}

/// The value of a CSV field whose column has the Arrow type `data_type`.
pub fn expected_cell(field: Option<&String>, data_type: &DataType) -> Cell {
    let Some(text) = field else {
        return Cell::Null;
    };
    match data_type {
        DataType::Float32 | DataType::Float64 => Cell::Float(text.parse().unwrap_or(f64::NAN)),
        DataType::Int8
        | DataType::Int16
        | DataType::Int32
        | DataType::Int64
        | DataType::Decimal128(..)
        | DataType::Decimal256(..) => Cell::Exact(exact(text)),
        DataType::Timestamp(..) => Cell::Text(con4_timestamp(text)),
        _ => Cell::Text(text.clone()),
    }
}

/// An exact number without leading zeros, trailing fraction zeros or a negative zero.
fn exact(text: &str) -> String {
    let (negative, digits) = text
        .strip_prefix('-')
        .map_or((false, text), |rest| (true, rest));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let magnitude = if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    };
    if negative && magnitude != "0" {
        format!("-{magnitude}")
    } else {
        magnitude
    }
}

/// A timestamp text with its fraction's trailing zeros removed.
fn con4_timestamp(text: &str) -> String {
    let (body, zone) = text
        .strip_suffix('Z')
        .map_or((text, ""), |body| (body, "Z"));
    match body.split_once('.') {
        Some((seconds, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            if fraction.is_empty() {
                format!("{seconds}{zone}")
            } else {
                format!("{seconds}.{fraction}{zone}")
            }
        }
        None => text.to_owned(),
    }
}

/// The value at `row` of `column`.
pub fn actual_cell(column: &ArrayRef, row: usize) -> Cell {
    if column.is_null(row) {
        return Cell::Null;
    }
    let any = column.as_any();
    match column.data_type() {
        DataType::Boolean => Cell::Text(value::<BooleanArray>(column).value(row).to_string()),
        DataType::Float32 => Cell::Float(f64::from(value::<Float32Array>(column).value(row))),
        DataType::Float64 => Cell::Float(value::<Float64Array>(column).value(row)),
        DataType::Utf8 => Cell::Text(value::<StringArray>(column).value(row).to_owned()),
        DataType::Date32 => Cell::Text(date(i64::from(value::<Date32Array>(column).value(row)))),
        DataType::Timestamp(TimeUnit::Microsecond, zone) => {
            let micros = value::<TimestampMicrosecondArray>(column).value(row);
            Cell::Text(timestamp(micros, zone.is_some()))
        }
        _ => exact_cell(any, column.data_type(), row),
    }
}

fn value<T: 'static>(column: &ArrayRef) -> &T {
    column.as_any().downcast_ref::<T>().unwrap()
}

/// The value of an integer or decimal column, or the name of an unexpected type.
fn exact_cell(any: &dyn std::any::Any, data_type: &DataType, row: usize) -> Cell {
    let text = match data_type {
        DataType::Int8 => any
            .downcast_ref::<Int8Array>()
            .unwrap()
            .value(row)
            .to_string(),
        DataType::Int16 => any
            .downcast_ref::<Int16Array>()
            .unwrap()
            .value(row)
            .to_string(),
        DataType::Int32 => any
            .downcast_ref::<Int32Array>()
            .unwrap()
            .value(row)
            .to_string(),
        DataType::Int64 => any
            .downcast_ref::<Int64Array>()
            .unwrap()
            .value(row)
            .to_string(),
        DataType::Decimal128(..) => any
            .downcast_ref::<Decimal128Array>()
            .unwrap()
            .value_as_string(row),
        DataType::Decimal256(..) => any
            .downcast_ref::<Decimal256Array>()
            .unwrap()
            .value_as_string(row),
        other => return Cell::Text(format!("unsupported type {other}")),
    };
    Cell::Exact(exact(&text))
}

/// `YYYY-MM-DD` of `days` since 1970-01-01.
fn date(days: i64) -> String {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The CON-4 text of a timestamp of `micros` microseconds since the epoch.
fn timestamp(micros: i64, with_time_zone: bool) -> String {
    let days = micros.div_euclid(86_400_000_000);
    let rest = micros.rem_euclid(86_400_000_000);
    let (seconds, fraction) = (rest / 1_000_000, rest % 1_000_000);
    let clock = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    let fraction = if fraction == 0 {
        String::new()
    } else {
        format!(".{fraction:06}").trim_end_matches('0').to_owned()
    };
    let zone = if with_time_zone { "Z" } else { "" };
    format!("{}T{clock}{fraction}{zone}", date(days))
}

/// The rows of `batches`.
pub fn actual_rows(batches: &[RecordBatch]) -> Vec<Vec<Cell>> {
    batches
        .iter()
        .flat_map(|batch| {
            (0..batch.num_rows())
                .map(|row| {
                    batch
                        .columns()
                        .iter()
                        .map(|column| actual_cell(column, row))
                        .collect()
                })
                .collect::<Vec<Vec<Cell>>>()
        })
        .collect()
}

/// Whether two values are equal: NULLs equal, exact numbers and texts equal, floats within
/// `tolerance` (relative) or exactly, NaN equal to NaN.
pub fn same(left: &Cell, right: &Cell, tolerance: Option<f64>) -> bool {
    match (left, right) {
        (Cell::Float(left), Cell::Float(right)) => {
            if left.is_nan() || right.is_nan() {
                return left.is_nan() && right.is_nan();
            }
            let both_zero = *left == 0.0 && *right == 0.0;
            let identical = left.to_bits() == right.to_bits() || both_zero;
            identical
                || tolerance.is_some_and(|tolerance| {
                    (left - right).abs() <= tolerance * left.abs().max(right.abs())
                })
        }
        _ => left == right,
    }
}

/// Sorts rows into a canonical order, for a comparison as multisets.
pub fn sorted(mut rows: Vec<Vec<Cell>>) -> Vec<Vec<Cell>> {
    rows.sort_by(|left, right| format!("{left:?}").cmp(&format!("{right:?}")));
    rows
}

/// The parts of the name `source` of a table. A dot between quotes separates nothing, and the
/// quotes are not part of the name; no model of Menura has a quote inside one (EXD-4.1).
pub fn identifiers(source: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut is_quoted = false;
    for character in source.chars() {
        match character {
            '"' => is_quoted = !is_quoted,
            '.' if !is_quoted => parts.push(String::new()),
            _ => parts.last_mut().unwrap().push(character),
        }
    }
    parts
}
