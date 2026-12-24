//! `[discover]`: the limits of the discover functions and the fields searched by value
//! (DIS-1.9). Every key is optional; a value out of its range is `value not allowed`.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use accipiter_ports::DiscoverSettings;
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;

/// The settings of `[discover]` of `table`, a configuration whose form is valid, with the default
/// of every absent key. A value out of its range is reported on its key and keeps the default.
pub fn discover(table: &Table, found: &mut Vec<Found>) -> DiscoverSettings {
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
        value_search_fields: value_search_fields(section, found),
    }
}

/// `discover.value_search_fields`: a list of different references, empty when absent.
fn value_search_fields(section: &Table, found: &mut Vec<Found>) -> Vec<String> {
    let key = "value_search_fields";
    let fields: Vec<String> = section
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let different: BTreeSet<&String> = fields.iter().collect();
    if different.len() != fields.len() {
        found.push(not_allowed(key));
    }
    fields
}

/// `value not allowed` on `discover.<key>`.
fn not_allowed(key: &str) -> Found {
    (format!("discover.{key}"), Problem::ValueNotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (DiscoverSettings, Vec<Found>) {
        let mut found = Vec::new();
        let settings = discover(&text.parse().unwrap(), &mut found);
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
            value_search_fields: Vec::new(),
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
            value_search_fields: vec!["ZONES.NAME".to_owned(), "ZONES.Name".to_owned()],
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn dis_1_9_a_reference_twice_is_not_allowed() {
        let (_, found) = read("[discover]\nvalue_search_fields = [\"A.B\", \"A.B\"]\n");
        assert_eq!(found, vec![not_allowed("value_search_fields")]);
    }
}
