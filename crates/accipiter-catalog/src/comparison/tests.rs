//! The matches and the order of a search, and the values that match (DIS-4.1 to DIS-4.5,
//! DIS-9.4b).

use super::element::Place::{AiContext, Description, Name, Synonym};
use super::folding::{folded, words};
use super::matching::{Class, match_of};
use super::*;
use crate::UsageTable;

fn text(searched: &str) -> SearchText {
    SearchText::new(searched, SearchLimits::default()).unwrap()
}

fn metric(reference: &str, texts: &[(Place, &str)]) -> SearchedElement {
    SearchedElement::new(ElementKind::Metric, reference, texts.iter().copied())
}

/// The references that `searched` finds in `elements`, in their order.
fn found<'a>(elements: &'a [SearchedElement], searched: &str) -> Vec<&'a str> {
    let answer = search(elements, &text(searched), &UsageTable::default());
    let matches = answer.matches.iter();
    matches
        .map(|found| elements[found.element].reference())
        .collect()
}

/// The class in which `searched` matches the only word `word`.
fn class(searched: &str, word: &str) -> Option<Class> {
    let element = metric(word, &[]);
    let found = match_of(&element, &text(searched), &mut 0)?;
    assert_eq!(found.0.len(), 1);
    Some(found.0[0].0)
}

// Covers: behavior/discover/search.md#1
#[test]
fn dis_4_2_a_typo_is_tolerated() {
    let elements = [metric("COLLECTION", &[]), metric("ENERGY", &[])];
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
        let refused = SearchText::new(searched, SearchLimits::default());
        assert_eq!(refused, Err(SearchTextRefused::TooFewCharacters));
    }
}

#[test]
fn dis_4_2b_every_word_must_match_and_the_worst_one_decides_the_place() {
    let elements = [
        metric("A", &[(Name, "energy"), (Description, "sold by zone")]),
        metric("B", &[(Name, "energy")]),
    ];
    let answer = search(&elements, &text("zone energy"), &UsageTable::default());
    let expected = Match {
        element: 0,
        matched_in: Description,
    };
    assert_eq!(answer.matches, [expected]);
}

#[test]
fn dis_4_2b_the_class_comes_before_the_place_and_the_worst_word_first() {
    let elements = [
        metric("START_NAME", &[(Name, "energyx zone")]),
        metric("EQUAL_AI", &[(AiContext, "energy zone")]),
        metric("EQUAL_SYNONYM", &[(Synonym, "energy zone")]),
        metric("ONE_AI", &[(AiContext, "energy"), (Name, "zone")]),
        metric(
            "BOTH",
            &[(AiContext, "energy"), (Description, "energy, zone")],
        ),
    ];
    let expected = ["EQUAL_SYNONYM", "BOTH", "ONE_AI", "EQUAL_AI", "START_NAME"];
    assert_eq!(found(&elements, "energy zone"), expected);
}

#[test]
fn dis_4_3_equal_matches_go_by_reference_and_then_by_kind_whatever_the_order_given() {
    let of = |kind, reference: &str| SearchedElement::new(kind, reference, [(Name, "energy")]);
    let mut elements = vec![
        of(ElementKind::Metric, "SALES"),
        of(ElementKind::Field, "SALES.KWH"),
        of(ElementKind::Dataset, "SALES"),
        of(ElementKind::Metric, "COST"),
    ];
    let order = |elements: &[SearchedElement]| {
        let answer = search(elements, &text("energy"), &UsageTable::default());
        let kinds = answer.matches.iter().map(|found| {
            let element = &elements[found.element];
            (element.reference().to_owned(), element.kind())
        });
        kinds.collect::<Vec<_>>()
    };
    let expected = [
        ("COST", ElementKind::Metric),
        ("SALES", ElementKind::Dataset),
        ("SALES", ElementKind::Metric),
        ("SALES.KWH", ElementKind::Field),
    ]
    .map(|(reference, kind)| (reference.to_owned(), kind));
    assert_eq!(order(&elements), expected);
    elements.reverse();
    assert_eq!(order(&elements), expected);
}

// Covers: behavior/discover/search.md#18
#[test]
fn dis_4_5_a_text_beyond_either_limit_is_refused() {
    let limits = SearchLimits::default();
    let long = "ñ".repeat(200);
    assert!(SearchText::new(&long, limits).is_ok());
    let too_long = Err(SearchTextRefused::TooLong);
    assert_eq!(SearchText::new(&format!("{long}ñ"), limits), too_long);
    let ten = "a b c d e f g h i j";
    assert!(SearchText::new(&format!("{ten} A b."), limits).is_ok());
    assert_eq!(SearchText::new(&format!("{ten} k"), limits), too_long);
    let value = ValueText::new(&format!("{ten} k"), limits);
    assert_eq!(value, Err(SearchTextRefused::TooLong));
}

#[test]
fn dis_9_4b_a_value_matches_when_it_contains_the_text_spaces_included() {
    let of = |searched| ValueText::new(searched, SearchLimits::default()).unwrap();
    assert!(of("santa cruz").matches("Departamento de SANTA CRUZ"));
    assert!(!of("santa cruz").matches("Santa  Cruz"));
    assert!(!of("santa cruz ").matches("Santa Cruz"));
}

#[test]
fn dis_9_4a_a_value_is_searched_by_at_least_two_letters_or_digits() {
    let refused = ValueText::new("a - ", SearchLimits::default());
    assert_eq!(refused, Err(SearchTextRefused::TooFewCharacters));
    assert!(ValueText::new("a-1", SearchLimits::default()).is_ok());
}

#[test]
fn dis_4_6_a_searched_text_is_not_in_its_debug_form() {
    assert_eq!(format!("{:?}", text("marker")), "SearchText(..)");
    let value = ValueText::new("marker", SearchLimits::default()).unwrap();
    assert_eq!(format!("{value:?}"), "ValueText(..)");
}

#[test]
fn ops_7_2_the_comparisons_grow_linearly_with_the_model() {
    // The text with the most words, each compared with every word of every element.
    let searched = text("qa qb qc qd qe qf qg qh qi qj");
    let comparisons = |elements: usize| {
        let described = [(Description, "qax qbx qcx qdx qex qfx qgx qhx qix qjx")];
        let of = |number| metric(&format!("METRIC_{number:05}"), &described);
        let elements: Vec<_> = (0..elements).map(of).collect();
        search(&elements, &searched, &UsageTable::default()).comparisons
    };
    let hundred = comparisons(100);
    assert_eq!(hundred, 100 * 10 * 12);
    assert!(comparisons(1_000) <= hundred * 10);
    assert!(comparisons(10_000) <= hundred * 100);
}
