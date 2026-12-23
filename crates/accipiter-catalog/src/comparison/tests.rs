//! The matches and the order of a search, and the values that match (DIS-4.1 to DIS-4.5,
//! DIS-9.4b).

use Place::{AiContext, Description, Name, Synonym};
use accipiter_contracts::discover::{DiscoverRejection, ElementKind, Place};
use accipiter_ports::SearchedValue as _;
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use super::folding::{folded, words};
use super::matching::{Class, Classes};
use super::*;
use crate::UsageTable;

fn text(searched: &str) -> Vec<String> {
    searched_words(searched, SearchLimits::default()).unwrap()
}

/// A catalog of metrics, each a reference with its texts.
fn metrics(metrics: &[(&str, &[(Place, &str)])]) -> SearchedCatalog {
    let mut catalog = GatheredTexts::default();
    for (reference, texts) in metrics {
        catalog.add(ElementKind::Metric, reference, texts.iter().copied());
    }
    catalog.finish()
}

/// The references that `searched` finds in `catalog`, in their order.
fn found<'a>(catalog: &'a SearchedCatalog, searched: &str) -> Vec<&'a str> {
    let answer = search(catalog, &text(searched), &UsageTable::default());
    let matches = answer.matches.iter();
    let element = |found: &Match| &catalog.elements()[found.element];
    matches
        .map(|found| element(found).reference.as_str())
        .collect()
}

/// The class in which `searched` matches the only word `word`.
fn class(searched: &str, word: &str) -> Option<Class> {
    let catalog = metrics(&[(word, &[])]);
    let classes = Classes::of(&text(searched), &catalog, &mut 0);
    let found = classes.match_of(&catalog.elements()[0], &mut 0)?;
    assert_eq!(found.0.len(), 1);
    Some(found.0[0].0)
}

// Covers: behavior/discover/search.md#1
#[test]
fn dis_4_2_a_typo_is_tolerated() {
    let elements = metrics(&[("COLLECTION", &[]), ("ENERGY", &[])]);
    assert_eq!(found(&elements, "colection"), ["COLLECTION"]);
}

// Covers: behavior/discover/search.md#9
#[test]
fn dis_4_2a_each_class_has_its_length() {
    assert_eq!(class("energy", "ENERGY"), Some(Class::Equal));
    assert_eq!(class("e", "ENERGY"), Some(Class::Start));
    assert_eq!(class("erg", "ENERGY"), Some(Class::Contained));
    assert_eq!(class("rg", "ENERGY"), None);
    assert_eq!(class("enrgy", "ENERGY"), Some(Class::Typo));
    assert_eq!(class("nrg", "ENERGY"), None);
}

#[test]
fn dis_4_2a_case_is_ignored_in_every_script() {
    for (searched, word) in [
        ("strasse", "Straße"),
        ("STRASSE", "straße"),
        ("ΣΑΣ", "σας"),
        ("DIYARBAKIR", "diyarbakır"),
        ("東京", "東京"),
        ("МОСКВА", "москва"),
    ] {
        assert_eq!(class(searched, word), Some(Class::Equal), "{searched}");
    }
}

// Covers: behavior/discover/search.md#24
#[test]
fn dis_4_2a_accents_and_compatible_forms_are_ignored() {
    for (searched, word) in [
        ("strasse", "Straße"),
        ("ΣΑΣ", "σας"),
        ("facturacion", "Facturación"),
        ("Facturación", "FACTURACION"),
        ("FI", "ﬁ"),
        // The same letters, written whole and as a letter and its marks.
        ("potosí", "potosi\u{301}"),
        ("NANDU", "ñandú"),
        ("istanbul", "İstanbul"),
        ("ΑΙ", "άΐ"),
        ("2", "²"),
        ("한국", "\u{1112}\u{1161}\u{11ab}\u{1100}\u{116e}\u{11a8}"),
    ] {
        assert_eq!(class(searched, word), Some(Class::Equal), "{searched}");
    }
}

#[test]
fn dis_4_2a_two_combining_marks_are_ignored_in_either_order() {
    let forms = [
        "a\u{323}\u{308}b",
        "a\u{308}\u{323}b",
        "ạ\u{308}b",
        "ä\u{323}b",
        "ab",
    ];
    for form in forms {
        assert_eq!(folded(form), "ab", "{form}");
    }
}

/// The definition of the rule, over every character before and after a mark, a letter and a digit.
#[test]
fn dis_4_2a_every_character_is_folded_as_the_definition_says() {
    let defined = |text: &str| -> String {
        text.nfkd()
            .filter(|character| !is_combining_mark(*character))
            .flat_map(char::to_uppercase)
            .flat_map(char::to_lowercase)
            .collect()
    };
    for character in '\0'..=char::MAX {
        let text = format!("a{character}\u{323}\u{301}{character}1");
        assert_eq!(folded(&text), defined(&text), "{character:?}");
    }
}

// Covers: behavior/discover/search.md#8
#[test]
fn dis_4_2b_a_label_with_an_accent_comes_before_a_description() {
    let elements = metrics(&[
        ("A_ZONE", &[(Description, "Facturación por zona")]),
        ("B_TOTAL", &[(Name, "Facturación")]),
    ]);
    assert_eq!(found(&elements, "facturacion"), ["B_TOTAL", "A_ZONE"]);
}

#[test]
fn dis_4_2a_a_word_ends_at_every_character_that_is_neither_a_letter_nor_a_digit() {
    let folded = folded("ZONES.Net_income (2026), 50%–x");
    let expected = ["zones", "net", "income", "2026", "50", "x"];
    assert_eq!(words(&folded).collect::<Vec<_>>(), expected);
}

// Covers: behavior/discover/search.md#12
#[test]
fn dis_4_2a_a_text_without_words_is_refused() {
    for searched in ["--", "", " \n"] {
        let refused = searched_words(searched, SearchLimits::default());
        assert_eq!(refused, Err(DiscoverRejection::on("text")));
    }
}

#[test]
fn dis_4_2b_every_word_must_match_and_the_worst_one_decides_the_place() {
    let elements = metrics(&[
        ("A", &[(Name, "energy"), (Description, "sold by zone")]),
        ("B", &[(Name, "energy")]),
    ]);
    let answer = search(&elements, &text("zone energy"), &UsageTable::default());
    let expected = Match {
        element: 0,
        matched_in: Description,
    };
    assert_eq!(answer.matches, [expected]);
}

#[test]
fn dis_4_2b_the_class_comes_before_the_place_and_the_worst_word_first() {
    let elements = metrics(&[
        ("START_NAME", &[(Name, "energyx zone")]),
        ("EQUAL_AI", &[(AiContext, "energy zone")]),
        ("EQUAL_SYNONYM", &[(Synonym, "energy zone")]),
        ("ONE_AI", &[(AiContext, "energy"), (Name, "zone")]),
        (
            "BOTH",
            &[(AiContext, "energy"), (Description, "energy, zone")],
        ),
    ]);
    let expected = ["EQUAL_SYNONYM", "BOTH", "ONE_AI", "EQUAL_AI", "START_NAME"];
    assert_eq!(found(&elements, "energy zone"), expected);
}

#[test]
fn dis_4_3_equal_matches_go_by_reference_and_then_by_kind_whatever_the_order_given() {
    let mut elements = [
        (ElementKind::Metric, "SALES"),
        (ElementKind::Field, "SALES.KWH"),
        (ElementKind::Dataset, "SALES"),
        (ElementKind::Metric, "COST"),
    ];
    let expected = [
        (ElementKind::Metric, "COST"),
        (ElementKind::Dataset, "SALES"),
        (ElementKind::Metric, "SALES"),
        (ElementKind::Field, "SALES.KWH"),
    ];
    for _ in 0..elements.len() {
        elements.rotate_left(1);
        let mut catalog = GatheredTexts::default();
        for (kind, reference) in elements {
            catalog.add(kind, reference, [(Name, "energy")]);
        }
        let answer = search(&catalog.finish(), &text("energy"), &UsageTable::default());
        let matches = answer.matches.iter();
        let order: Vec<_> = matches.map(|found| elements[found.element]).collect();
        assert_eq!(order, expected);
    }
}

// Covers: behavior/discover/search.md#18
#[test]
fn dis_4_5_a_text_beyond_either_limit_is_refused() {
    let limits = SearchLimits::default();
    let long = "ñ".repeat(200);
    assert!(searched_words(&long, limits).is_ok());
    let too_long = Err(DiscoverRejection::SearchTooLong);
    assert_eq!(searched_words(&format!("{long}ñ"), limits), too_long);
    let ten = "a b c d e f g h i j";
    assert!(searched_words(&format!("{ten} A b."), limits).is_ok());
    assert_eq!(searched_words(&format!("{ten} k"), limits), too_long);
    let value = ValueText::new(&format!("{ten} k"), limits);
    assert_eq!(value, Err(DiscoverRejection::SearchTooLong));
}

#[test]
fn dis_9_4b_a_value_matches_when_it_contains_the_text_spaces_included() {
    let of = |searched| ValueText::new(searched, SearchLimits::default()).unwrap();
    assert!(of("santa cruz").matches("Departamento de SANTA CRUZ"));
    assert!(!of("santa cruz").matches("Santa  Cruz"));
    assert!(!of("santa cruz ").matches("Santa Cruz"));
}

// Covers: behavior/discover/search.md#16
#[test]
fn dis_9_4b_a_value_matches_without_its_accents() {
    let of = |searched| ValueText::new(searched, SearchLimits::default()).unwrap();
    for value in ["Potosí", "Potosi\u{301}", "POTOSÍ", "Cerro de Potosí"] {
        assert!(of("potosi").matches(value), "{value}");
        assert!(of("potosí").matches(value), "{value}");
    }
    assert!(!of("potosi").matches("Potos"));
}

#[test]
fn dis_9_4a_a_value_is_searched_by_at_least_two_letters_or_digits() {
    let refused = ValueText::new("a - ", SearchLimits::default());
    assert_eq!(refused, Err(DiscoverRejection::on("text")));
    assert!(ValueText::new("a-1", SearchLimits::default()).is_ok());
}

#[test]
fn dis_4_6_a_searched_text_is_not_in_its_debug_form() {
    let value = ValueText::new("marker", SearchLimits::default()).unwrap();
    assert_eq!(format!("{value:?}"), "ValueText(..)");
}

#[test]
fn ops_7_2_the_work_grows_linearly_with_the_model() {
    // The text with the most words, each compared with every word of every element.
    let searched = text("qa qb qc qd qe qf qg qh qi qj");
    let steps = |elements: usize| {
        let mut catalog = GatheredTexts::default();
        for number in 0..elements {
            // No two elements share a word, so that nothing is saved by sharing it.
            let own = |start| format!("q{start}{number:05}");
            let description = ('a'..='j').map(own).collect::<Vec<_>>().join(" ");
            let texts = [(Description, description.as_str())];
            catalog.add(ElementKind::Metric, &format!("METRIC{number:05}"), texts);
        }
        search(&catalog.finish(), &searched, &UsageTable::default()).steps
    };
    let hundred = steps(100);
    // For each word searched, every word is classed and looked at, and what it does not share
    // with the word before it is read.
    let read = 10 * (6 + 99 + 9) + 1 + (11 + 99 + 9);
    assert_eq!(hundred, 10 * (2 * 100 * 11 + read));
    assert!(steps(1_000) <= hundred * 10);
    assert!(steps(10_000) <= hundred * 100);
}

#[test]
fn dis_4_2a_the_tolerance_depends_on_the_characters_of_the_searched_word() {
    for (searched, word, expected) in [
        ("zon", "zen", None),
        ("zome", "zone", Some(Class::Typo)),
        ("colecti", "collectio", None),
        ("colectin", "collection", Some(Class::Typo)),
        ("colectin", "collections", None),
    ] {
        assert_eq!(class(searched, word), expected, "{searched} {word}");
    }
}
