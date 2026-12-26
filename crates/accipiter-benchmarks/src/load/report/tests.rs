use super::*;

/// A phase of `requests` people, each of whom asked once, with their records and receipts.
fn world(requests: u64) -> (Happened, Records, BTreeMap<String, String>) {
    let ids = || (0..requests).map(|number| format!("r{number}"));
    let asked = ids().map(|request_id| Asked {
        sender: Sender::Person,
        took: Duration::from_millis(10),
        status: 200,
        code: None,
        request_id,
        receipt: Some("signed".to_owned()),
    });
    let records = ids().zip(0..).map(|(id, number)| {
        let record = Recorded {
            start: Some(number + 1),
            end: Some(requests + number + 1),
            lane: "screen".to_owned(),
            subject: format!("person-{number}"),
            status: "ok".to_owned(),
            receipt_id: Some(format!("c{number}")),
        };
        (id, record)
    });
    let receipts = ids()
        .zip(0..)
        .map(|(id, number): (_, u64)| (id, format!("c{number}")));
    let happened = Happened {
        asked: asked.collect(),
        seen: vec![seen(2, 1)],
    };
    (happened, records.collect(), receipts.collect())
}

fn seen(busy: u64, queued: u64) -> Seen {
    Seen {
        lane: "screen".to_owned(),
        workers: 2,
        busy,
        queued,
    }
}

/// The names of the findings after `change` spoils the world of ten requests.
fn findings(
    change: impl FnOnce(&mut Happened, &mut Records, &mut BTreeMap<String, String>),
) -> Vec<&'static str> {
    let (mut happened, mut records, mut receipts) = world(10);
    change(&mut happened, &mut records, &mut receipts);
    let quiet = Happened {
        asked: Vec::new(),
        seen: Vec::new(),
    };
    let report = Report::new(&quiet, &happened, &records, &receipts);
    report.findings.iter().map(|found| found.finding).collect()
}

#[test]
fn tst_2_10a_a_run_as_the_rules_say_has_no_finding() {
    assert_eq!(findings(|_, _, _| ()), Vec::<&str>::new());
    let limited = findings(|happened, records, _| {
        happened.asked[0].status = 429;
        happened.asked[0].code = Some("ACC_LIM_QUEUE_FULL".to_owned());
        records.get_mut("r0").unwrap().status = "error".to_owned();
    });
    assert_eq!(limited, Vec::<&str>::new());
}

#[test]
fn tst_2_10a_each_thing_the_rules_forbid_is_a_finding() {
    let lane = "a request waited for a process of another lane (LIM-2.5)";
    assert_eq!(
        findings(|happened, _, _| happened.seen.push(seen(1, 1))),
        [lane]
    );
    let agents = |records: &mut Records| records.get_mut("r3").unwrap().lane = "agents".to_owned();
    assert_eq!(findings(|_, records, _| agents(records)), [lane]);
    let error = findings(|happened, records, _| {
        happened.asked[0].status = 503;
        happened.asked[0].code = Some("ACC_EXD_SOURCE_UNAVAILABLE".to_owned());
        records.get_mut("r0").unwrap().status = "error".to_owned();
    });
    assert_eq!(
        error,
        ["an error that is not one of the limits (TST-2.10a)"]
    );
    let records = "a request without its records (REC-1.5)";
    let ended = |records: &mut Records| records.get_mut("r1").unwrap().end = None;
    assert_eq!(findings(|_, records, _| ended(records)), [records]);
    let receipt = findings(|_, _, receipts| drop(receipts.remove("r2")));
    assert_eq!(receipt, ["a request without its receipt (REC-1.5)"]);
}

#[test]
fn lim_5_3_a_user_behind_a_plain_queue_is_a_finding() {
    let found = findings(|_, records, _| {
        for (id, record) in records.iter_mut() {
            if id != "r9" {
                record.subject = "hurried".to_owned();
            }
        }
    });
    assert_eq!(
        found,
        ["a user waited more turns than the ring allows (LIM-5.3)"]
    );
}

#[test]
fn tst_2_10a_the_report_has_the_percentiles_and_no_time_is_a_finding() {
    let (mut loaded, records, receipts) = world(100);
    loaded.asked[7].took = Duration::from_secs(90);
    let report = Report::new(&loaded, &loaded, &records, &receipts);
    assert_eq!(report.findings, Vec::new());
    let times = &report.json()["times"];
    assert_eq!(times[0]["with_load"], false);
    assert_eq!(times[1]["p50_ms"], 10.0);
    assert_eq!(times[1]["p99_ms"], 90_000.0);
    assert!(report.text().contains("p99 90000.0"), "{}", report.text());
}
