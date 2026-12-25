//! `[discover]`: the limits of the discover functions and the fields searched by value
//! (DIS-1.9). Every key is optional; a value out of its range is `value not allowed`.

use std::num::NonZeroU64;
use std::ops::RangeInclusive;

use accipiter_ports::{DeclaredFields, DiscoverSettings};
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;

/// The most fields searched by value (DIS-9.1a).
const VALUE_SEARCH_FIELDS_MAX: u64 = 20;

/// The settings of `[discover]` of `table`, a configuration whose form is valid, with the default
/// of every absent key. `admitted` is the requests per minute of a user, when they are valid. A
/// value out of its range is reported on its key and keeps the default.
pub fn discover(
    table: &Table,
    admitted: Option<NonZeroU64>,
    found: &mut Vec<Found>,
) -> DiscoverSettings {
    let Some(section) = table_at(table, "discover") else {
        return DiscoverSettings::default();
    };
    let default = DiscoverSettings::default();
    let mut within = |key: &str, range: RangeInclusive<u32>, default: u32| {
        let Some(value) = section.get(key) else {
            return default;
        };
        value
            .as_integer()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| range.contains(value))
            .unwrap_or_else(|| {
                found.push(not_allowed(key));
                default
            })
    };
    DiscoverSettings {
        search_max_chars: within("search_max_chars", 1..=1_000, default.search_max_chars),
        search_page_size: within("search_page_size", 1..=500, default.search_page_size),
        values_max: within("values_max", 1..=10_000, default.values_max),
        value_search_max_distinct: within(
            "value_search_max_distinct",
            1..=100_000,
            default.value_search_max_distinct,
        ),
        value_search_max_matches: within(
            "value_search_max_matches",
            1..=100,
            default.value_search_max_matches,
        ),
        value_search_fields: value_search_fields(section, admitted, found),
    }
}

/// `discover.value_search_fields`: none when absent. Each could be the reference of a field in some
/// model, and none is written twice (DIS-9.2a); and they are at most [`VALUE_SEARCH_FIELDS_MAX`]
/// and fewer than `admitted`, the requests per minute of a user of the most limited lane, or no search would fit in it
/// (DIS-9.1a).
fn value_search_fields(
    section: &Table,
    admitted: Option<NonZeroU64>,
    found: &mut Vec<Found>,
) -> DeclaredFields {
    let key = "value_search_fields";
    let fields: Vec<String> = section
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let count = u64::try_from(fields.len()).unwrap_or(u64::MAX);
    if count > VALUE_SEARCH_FIELDS_MAX || admitted.is_some_and(|admitted| count >= admitted.get()) {
        found.push(not_allowed(key));
        return DeclaredFields::default();
    }
    DeclaredFields::new(fields).unwrap_or_else(|_| {
        found.push((format!("discover.{key}"), Problem::ValueSearchFieldInvalid));
        DeclaredFields::default()
    })
}

/// `value not allowed` on `discover.<key>`.
fn not_allowed(key: &str) -> Found {
    (format!("discover.{key}"), Problem::ValueNotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `[discover]` of `text`, with 120 requests per minute.
    fn read(text: &str) -> (DiscoverSettings, Vec<Found>) {
        read_with(text, 120)
    }

    fn read_with(text: &str, admitted: u64) -> (DiscoverSettings, Vec<Found>) {
        let mut found = Vec::new();
        let settings = discover(
            &text.parse().unwrap(),
            NonZeroU64::new(admitted),
            &mut found,
        );
        (settings, found)
    }

    #[test]
    fn dis_1_9_every_key_is_optional_and_has_its_default() {
        let expected = DiscoverSettings {
            search_max_chars: 200,
            search_page_size: 50,
            values_max: 1_000,
            value_search_max_distinct: 10_000,
            value_search_max_matches: 20,
            value_search_fields: DeclaredFields::default(),
        };
        for text in ["", "[discover]\n"] {
            assert_eq!(read(text), (expected.clone(), Vec::new()), "{text}");
        }
    }

    #[test]
    fn dis_1_9_the_ends_of_each_range_are_allowed_and_what_is_outside_is_not() {
        let ranges = [
            ("search_max_chars", 1_000),
            ("search_page_size", 500),
            ("values_max", 10_000),
            ("value_search_max_distinct", 100_000),
            ("value_search_max_matches", 100),
        ];
        for (key, largest) in ranges {
            for value in [1, largest] {
                let (_, found) = read(&format!("[discover]\n{key} = {value}\n"));
                assert_eq!(found, Vec::new(), "{key} = {value}");
            }
            for value in [i64::MIN, -1, 0, largest + 1, i64::MAX] {
                let (_, found) = read(&format!("[discover]\n{key} = {value}\n"));
                assert_eq!(found, vec![not_allowed(key)], "{key} = {value}");
            }
        }
    }

    // Covers: behavior/discover/catalog.md#24
    #[test]
    fn dis_1_9_row_24_values_max_0_names_its_key_and_problem() {
        let (_, found) = read("[discover]\nvalues_max = 0\n");
        let (key, problem) = &found[0];
        assert_eq!(
            format!("{key}: {}", problem.message()),
            "discover.values_max: value not allowed"
        );
    }

    #[test]
    fn dis_1_9_the_keys_given_are_the_ones_used() {
        let (settings, found) = read(
            "[discover]\nsearch_max_chars = 1\nsearch_page_size = 2\nvalues_max = 3\n\
             value_search_max_distinct = 4\nvalue_search_max_matches = 5\n\
             value_search_fields = [\"ZONES.NAME\", \"ZONES.Name\"]\n",
        );
        assert_eq!(found, Vec::new());
        let expected = DiscoverSettings {
            search_max_chars: 1,
            search_page_size: 2,
            values_max: 3,
            value_search_max_distinct: 4,
            value_search_max_matches: 5,
            value_search_fields: DeclaredFields::new(vec![
                "ZONES.NAME".to_owned(),
                "ZONES.Name".to_owned(),
            ])
            .unwrap(),
        };
        assert_eq!(settings, expected);
    }

    // Covers: behavior/discover/search.md#23
    #[test]
    fn dis_9_2a_row_23_a_text_that_is_no_reference_or_a_repeated_one_stops_the_start() {
        for fields in ["[\"GEOGRAPHY\"]", "[\"A.B\", \"C.D\", \"A.B\"]"] {
            let (_, found) = read(&format!("[discover]\nvalue_search_fields = {fields}\n"));
            let key = "discover.value_search_fields".to_owned();
            assert_eq!(found, [(key, Problem::ValueSearchFieldInvalid)]);
        }
        let message = Problem::ValueSearchFieldInvalid.message();
        assert_eq!(message, "ACC_DIS_VALUE_SEARCH_FIELD_INVALID");
    }

    #[test]
    fn dis_9_1a_at_most_20_fields_and_fewer_than_the_requests_per_minute() {
        let declared = |count: u32, admitted| {
            let fields: Vec<String> = (0..count).map(|one| format!("\"A.F{one}\"")).collect();
            let text = format!("[discover]\nvalue_search_fields = [{}]\n", fields.join(","));
            read_with(&text, admitted).1
        };
        let refused = [not_allowed("value_search_fields")];
        assert_eq!(declared(20, 120), []);
        assert_eq!(declared(21, 120), refused);
        assert_eq!(declared(4, 5), []);
        assert_eq!(declared(5, 5), refused);
        assert_eq!(declared(0, 1), []);
    }
}
