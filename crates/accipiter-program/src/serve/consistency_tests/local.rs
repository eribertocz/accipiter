//! A replica whose places, Mergus catalog and data are all on local disk, with no object store
//! (ADM-10.12 to ADM-10.14): test cases 19 to 22 of `spec/behavior/admin/delivery.md`.

use super::observe::refused;
use super::run::{Kind, Run};
use super::{P1, P2, P3};

/// A run on local disk whose pointer names `P1`, with the conformance model active, or `None`
/// when an input is absent outside CI.
pub(super) fn run_on_p1(name: &str) -> Option<Run> {
    let run = Run::on_disk(name, &[P1, P2, P3])?;
    run.publish(P1, Kind::Valid);
    run.activate_model(P1);
    Some(run)
}

#[test]
fn adm_10_13_cases_19_and_21_a_local_catalog_is_adopted_read_again_and_queried() {
    let Some(run) = run_on_p1("local-catalog") else {
        return;
    };
    let replica = run.replica("replica");
    run.ask(&replica, None).assert_only(P1, "at start");
    run.publish(P2, Kind::Valid);
    run.read_pointer(&replica);
    run.ask(&replica, None)
        .assert_only(P2, "after the next read");
    assert_eq!(run.events.alarms(), Vec::<String>::new());
}

#[test]
fn adm_10_14_case_22_the_place_of_mergus_is_adopted_as_its_catalog_is() {
    // One run for each form: a single replica holds a place on local disk (OPS-2.8).
    for (name, end) in [("location", ""), ("location-bar", "/")] {
        let Some(run) = run_on_p1(name) else {
            return;
        };
        let replica = run.replica_of_the_place_of_mergus("replica", end);
        run.ask(&replica, None).assert_only(P1, name);
        assert_eq!(run.events.alarms(), Vec::<String>::new());
    }
}

#[test]
fn adm_10_13_case_20_without_a_catalog_a_data_request_has_no_publication() {
    let Some(run) = run_on_p1("no-catalog") else {
        return;
    };
    let replica = run.replica_without_catalog("replica");
    let code = run.runtime.block_on(refused(&replica.path, None));
    assert_eq!(code, "ACC_REC_NO_DATA_PUBLICATION");
    assert_eq!(run.events.alarms(), Vec::<String>::new());
}
