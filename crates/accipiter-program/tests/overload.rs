//! LIM-10 and LIM-2.7 over real worker processes, the real door and real tokens: what a replica
//! answers when it has no more places, and what an operator can still do.

#![cfg(test)]

mod cache_support;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::io::Write as _;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use accipiter_core::ClientLimits;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::ISOLATION;
use isolation_support::{Clients, Replica, question};
use lanes_support::{replica_for, settings};

const PATIENCE: Duration = Duration::from_secs(60);

/// The most requests in progress of these replicas.
const MAXIMUM: u32 = 16;

/// The clients of a replica that answers at most [`MAXIMUM`] requests at once.
fn few() -> Clients {
    let limits = ClientLimits {
        max_in_flight_requests: MAXIMUM,
        ..ClientLimits::default()
    };
    Clients {
        limits,
        ..Clients::default()
    }
}

/// The answer to the total amount with `token`.
fn ask(replica: &Replica, token: &str) -> Answer {
    let body = question("total_amount", "json", "");
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// The code of the error `answer`.
fn code(answer: &Answer) -> String {
    answer.json()["code"].as_str().unwrap().to_owned()
}

/// `count` requests to `replica` whose bodies never arrive.
fn in_progress(replica: &Replica, count: u32) -> Vec<TcpStream> {
    let open = (0..count).map(|_| {
        let mut stream = TcpStream::connect(replica.address).unwrap();
        let head = "POST /v1/query HTTP/1.1\r\nHost: a.test.example\r\n\
                    Content-Type: application/json\r\nContent-Length: 10\r\n\r\n";
        stream.write_all(head.as_bytes()).unwrap();
        stream
    });
    let open = open.collect();
    thread::sleep(Duration::from_millis(300));
    open
}

// Covers: behavior/limits/lanes-and-fairness.md#16
#[test]
fn lim_10_1_a_replica_without_places_refuses_at_once_and_still_says_it_lives() {
    let settings = settings(&["screen"], PATIENCE);
    let Some((replica, watch)) = replica_for("overload-full", &settings, &ISOLATION, few()) else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    let open = in_progress(&replica, MAXIMUM);
    let refused = ask(&replica, reader);
    assert_eq!(refused.status, 503, "{}", refused.text());
    assert_eq!(code(&refused), "ACC_LIM_OVERLOADED");
    assert_eq!(refused.header("retry-after"), Some("1"));
    assert_eq!(watch.reached().len(), 0);
    let lives = replica.send(&Call::new("GET", "/healthz", None));
    assert_eq!(lives.status, 200);
    drop(open);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(ask(&replica, reader).status, 200);
}

/// The identifier of the one request whose status `replica` keeps, once it keeps it (API-6).
fn only_request(replica: &Replica) -> String {
    let statuses = replica.root.join("durable/requests");
    for _ in 0..600 {
        let first = std::fs::read_dir(&statuses).ok();
        if let Some(Ok(request)) = first.and_then(|mut requests| requests.next()) {
            return request.file_name().into_string().unwrap();
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("no request is kept");
}

// Covers: behavior/limits/lanes-and-fairness.md#5
// Covers: behavior/limits/lanes-and-fairness.md#15
#[test]
fn lim_2_7_with_every_lane_full_an_operator_cancels_and_another_user_does_not() {
    let settings = settings(&["screen"], PATIENCE);
    let Some((replica, watch)) = replica_for("overload-operator", &settings, &ISOLATION, few())
    else {
        return;
    };
    let reader = &replica.profile("reader-north").token;
    let other = &replica.profile("reader-south").token;
    let scopes = ["accipiter:query", "accipiter:operate"];
    let operator = replica.token("operator-1", &scopes, "NORTH");
    watch.close(Some("screen"));
    let body = question("total_amount", "arrow", "");
    let queried = Call::new("POST", "/v1/query", Some(reader)).with_body(&body);
    thread::scope(|scope| {
        let running = scope.spawn(|| watch.expected(replica.send(&queried)));
        watch.until_reached(1);
        let path = format!("/v1/requests/{}", only_request(&replica));
        let waiting = scope.spawn(|| watch.expected(ask(&replica, other)));
        watch.until_queued("screen", 1);
        assert_eq!(code(&ask(&replica, other)), "ACC_LIM_QUEUE_FULL");

        let unknown = "/v1/requests/01890a5d-ac96-774b-bcce-b302099a8057";
        let refusals = [path.as_str(), unknown].map(|path| {
            let answer = replica.send(&Call::new("DELETE", path, Some(other)));
            let mut refusal = answer.json();
            refusal.as_object_mut().unwrap().remove("request_id");
            (answer.status, refusal)
        });
        assert_eq!(refusals[0], refusals[1]);
        assert_eq!(refusals[0].0, 404);

        // The places of the requests in progress are taken too.
        let _open = in_progress(&replica, MAXIMUM - 2);
        assert_eq!(code(&ask(&replica, reader)), "ACC_LIM_OVERLOADED");
        let cancelled = replica.send(&Call::new("DELETE", &path, Some(&operator)));
        assert_eq!(cancelled.status, 202, "{}", cancelled.text());
        // The replica reads the mark at least every second (API-6.2).
        thread::sleep(Duration::from_secs(3));
        watch.close(None);
        assert_eq!(code(&running.join().unwrap()), "ACC_REC_CANCELLED");
        assert_eq!(waiting.join().unwrap().status, 200);
    });
}
