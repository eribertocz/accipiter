//! The declared fields over models and publications that change: what a search covers and the
//! alarms (DIS-9.1a, DIS-9.2a, DIS-9.3).

mod world;

use std::sync::atomic::Ordering;

use accipiter_ports::AlarmChange;
use serde_json::json;

use super::*;
use crate::user_catalog::MadeCatalog;
use world::{FIELDS, MAX_DISTINCT, Search, World, both, catalog, model};

const EXCLUDED: &str = "value_search_field_excluded";
const TOO_LARGE: &str = "value_search_field_too_large";
use AlarmChange::{Closed, Opened};

// Covers: behavior/discover/search.md#3
// Covers: behavior/discover/search.md#13
#[tokio::test]
async fn dis_9_2a_a_new_publication_takes_a_field_out_at_once_and_another_returns_it() {
    let (world, fields) = World::new(&['2']);
    let user = both();
    fields.advance().await;
    assert_eq!(world.changes(), []);
    world.adopt('2');
    // Before the check in the background: a search does not wait for it.
    assert_eq!(Search::over('2', &user).read(&fields), [FIELDS[0]]);
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Opened)]);
    world.adopt('3');
    assert_eq!(Search::over('3', &user).read(&fields), FIELDS);
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Closed)]);
}

#[tokio::test]
async fn dis_9_2a_a_new_model_is_checked_too() {
    let (world, fields) = World::new(&['1']);
    fields.advance().await;
    *world.model.lock().unwrap() = model('b');
    fields.advance().await;
    let expected = [(EXCLUDED, Opened), (EXCLUDED, Closed)];
    assert_eq!(world.changes(), expected);
}

// Covers: behavior/discover/search.md#21
#[tokio::test]
async fn dis_9_2a_a_session_pinned_to_a_publication_where_the_field_is_personal_does_not_read_it() {
    let (world, fields) = World::new(&['1']);
    world.adopt('2');
    fields.advance().await;
    let user = catalog("user", &[(FIELDS[0], "integer"), (FIELDS[1], "text")]);
    assert_eq!(Search::over('1', &user).read(&fields), [""; 0]);
    fields.advance().await;
    assert_eq!(world.changes(), []);
}

// Covers: behavior/discover/search.md#14
#[tokio::test]
async fn dis_9_2a_the_type_a_search_finds_opens_and_closes_the_alarm() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    for (kind, read, change) in [("integer", 0, Opened), ("text", 1, Closed)] {
        let user = catalog("user", &[(FIELDS[0], kind), ("OTHER.FIELD", "integer")]);
        let (cost, fields_read, _) = Search::over('1', &user).covers(&fields);
        assert_eq!((cost, fields_read.len()), (1, read));
        fields.advance().await;
        assert_eq!(world.changes(), [(EXCLUDED, change)]);
    }
}

#[tokio::test]
async fn dis_9_2a_a_new_model_or_publication_forgets_the_type_until_a_search_finds_it() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    let user = catalog("user", &[(FIELDS[0], "integer")]);
    let opened_by_a_search = async |digit| {
        Search::over(digit, &user).read(&fields);
        fields.advance().await;
        assert_eq!(world.changes(), [(EXCLUDED, Opened)]);
    };
    opened_by_a_search('1').await;
    world.adopt('2');
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Closed)]);
    opened_by_a_search('2').await;
    *world.model.lock().unwrap() = model('b');
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Closed)]);
}

#[tokio::test]
async fn dis_9_3_a_field_that_stops_being_text_is_no_longer_too_large() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    let (text, number) = (both(), catalog("user", &[(FIELDS[0], "integer")]));
    fields.admits(&Search::over('1', &text).scope(), FIELDS[0], 4);
    fields.advance().await;
    world.adopt('2');
    fields.advance().await;
    Search::over('2', &number).read(&fields);
    fields.advance().await;
    world.changes();
    world.adopt('3');
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Closed)]);
}

#[tokio::test]
async fn dis_9_1a_the_cost_is_every_declared_field_of_the_catalog_of_the_user() {
    let (_, fields) = World::new(&['1']);
    let seen = |catalog: &MadeCatalog| Search::over('1', catalog).covers(&fields).0;
    assert_eq!(seen(&both()), 2, "a personal field counts too");
    assert_eq!(seen(&catalog("one", &[(FIELDS[1], "text")])), 1);
    assert_eq!(seen(&catalog("none", &[("OTHER.FIELD", "text")])), 0);
}

#[tokio::test]
async fn dis_9_4a_a_list_asks_for_two_values_more_than_the_maximum() {
    let (_, fields) = World::new(&[]);
    let user = both();
    let searched = fields.fields(&Search::over('1', &user).scope()).await;
    for (field, expected) in searched.fields.iter().zip(FIELDS) {
        let SearchedField::Read {
            reference,
            dataset,
            question: accipiter_contracts::documents::request::RequestForm::Query(question),
        } = field
        else {
            panic!("a list that is read, not {field:?}");
        };
        assert_eq!(reference, expected);
        assert_eq!(dataset, expected.split_once('.').unwrap().0);
        let extension = &question["nonportable_extensions"][0]["data"];
        assert_eq!(extension["limit"], json!(MAX_DISTINCT + 2));
        assert_eq!(extension.get("filters"), None);
    }
}

// Covers: behavior/discover/search.md#6
#[tokio::test]
async fn dis_9_3_a_field_with_too_many_values_is_remembered_for_its_permissions_only() {
    let (world, fields) = World::new(&[]);
    fields.advance().await;
    let (wide, narrow) = (both(), catalog("narrow", &[(FIELDS[0], "text")]));
    let search = Search::over('1', &wide);
    assert!(fields.admits(&search.scope(), FIELDS[0], 3));
    assert!(!fields.admits(&search.scope(), FIELDS[0], 4));
    let expected = (2, vec![FIELDS[1].to_owned()], vec![FIELDS[0].to_owned()]);
    assert_eq!(search.covers(&fields), expected);
    assert_eq!(Search::over('1', &narrow).read(&fields), [FIELDS[0]]);
    assert_eq!(Search::over('2', &wide).read(&fields), FIELDS);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)]);
}

#[tokio::test]
async fn dis_9_3_the_alarm_closes_when_a_later_publication_has_fewer_values() {
    let (world, fields) = World::new(&['3']);
    fields.advance().await;
    let (wide, narrow) = (both(), catalog("narrow", &[(FIELDS[1], "text")]));
    fields.admits(&Search::over('1', &wide).scope(), FIELDS[1], 4);
    fields.admits(&Search::over('1', &narrow).scope(), FIELDS[1], 1);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)], "still too large");
    world.adopt('2');
    fields.advance().await;
    assert_eq!(world.changes(), [], "nobody has read it yet");
    fields.admits(&Search::over('2', &wide).scope(), FIELDS[1], 2);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Closed)]);
    fields.admits(&Search::over('2', &wide).scope(), FIELDS[1], 4);
    fields.advance().await;
    world.changes();
    world.adopt('3');
    fields.advance().await;
    let expected = [(EXCLUDED, Opened), (TOO_LARGE, Closed)];
    assert_eq!(
        world.changes(),
        expected,
        "a personal field is only left out"
    );
}

#[tokio::test]
async fn dis_9_3_a_field_found_too_large_before_the_check_raises_its_alarm_at_the_next_search() {
    let (world, fields) = World::new(&[]);
    let user = both();
    let search = Search::over('1', &user);
    assert!(!fields.admits(&search.scope(), FIELDS[0], 4));
    fields.advance().await;
    assert_eq!(world.changes(), [], "nothing was checked when it was found");
    assert_eq!(search.read(&fields), [FIELDS[1]]);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)]);
}

#[tokio::test]
async fn dis_9_3_a_publication_that_returns_raises_the_alarm_again() {
    let (world, fields) = World::new(&[]);
    let user = both();
    for (digit, values, change) in [('1', 4, Opened), ('2', 2, Closed)] {
        world.adopt(digit);
        fields.advance().await;
        fields.admits(&Search::over(digit, &user).scope(), FIELDS[0], values);
        fields.advance().await;
        assert_eq!(world.changes(), [(TOO_LARGE, change)]);
    }
    world.adopt('1');
    fields.advance().await;
    assert_eq!(Search::over('1', &user).read(&fields), [FIELDS[1]]);
    fields.advance().await;
    assert_eq!(world.changes(), [(TOO_LARGE, Opened)]);
}

#[tokio::test]
async fn dis_9_3_at_most_1_000_fields_are_remembered_and_the_first_leaves_first() {
    let (_, fields) = World::new(&[]);
    let names: Vec<String> = (0..=1_000).map(|user| format!("user-{user}")).collect();
    let users: Vec<_> = names
        .iter()
        .map(|name| catalog(name, &[(FIELDS[0], "text")]))
        .collect();
    for user in &users {
        fields.admits(&Search::over('1', user).scope(), FIELDS[0], 4);
    }
    let read = |user: &MadeCatalog| Search::over('1', user).read(&fields).len();
    assert_eq!(users.first().map(read), Some(1));
    assert_eq!(users.get(1).map(read), Some(0));
    assert_eq!(users.last().map(read), Some(0));
}

#[tokio::test]
async fn dis_9_2a_an_alarm_the_audit_log_does_not_confirm_is_tried_again() {
    let (world, fields) = World::new(&['1']);
    world.audit_down.store(true, Ordering::SeqCst);
    fields.advance().await;
    world.audit_down.store(false, Ordering::SeqCst);
    fields.advance().await;
    fields.advance().await;
    assert_eq!(world.changes(), [(EXCLUDED, Opened)]);
}

#[tokio::test]
async fn dis_9_2a_without_a_publication_nothing_is_checked() {
    let (world, fields) = World::new(&['1']);
    *world.publication.lock().unwrap() = PublicationState::None;
    fields.advance().await;
    assert_eq!(world.changes(), []);
}
