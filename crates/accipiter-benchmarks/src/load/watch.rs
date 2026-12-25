//! What `GET /v1/admin/status` says of the lanes while the requests run (LIM-11.4a): that each
//! was full when the test needs it, and that no request of a lane waited while a process of that
//! lane was free, as one that waited for a process of another lane would.

use serde_json::Value;

use super::LoadError;
use super::exchange::Call;
use super::replica::Replica;

/// A lane at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The name of the lane.
    pub lane: String,
    /// Its worker processes.
    pub workers: u64,
    /// Those that run a query.
    pub busy: u64,
    /// The requests in its queue.
    pub queued: u64,
}

impl Seen {
    /// Whether every process runs a query and requests wait.
    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.busy >= self.workers && self.queued > 0
    }

    /// Whether a request waits while a process of the lane is free.
    #[must_use]
    pub const fn waits_for_nothing(&self) -> bool {
        self.busy < self.workers && self.queued > 0
    }
}

/// The lanes of `replica` now, for the operator whose token is `token`.
///
/// # Errors
///
/// [`LoadError`] when the replica does not answer its status.
pub fn look(replica: &Replica, token: &str) -> Result<Vec<Seen>, LoadError> {
    let answer = replica.send(&Call {
        method: "GET",
        path: "/v1/admin/status",
        token,
        body: None,
    })?;
    let status = answer.json();
    lanes(&status).ok_or_else(|| LoadError::new("read the status", status))
}

/// The lanes of the document `status`.
fn lanes(status: &Value) -> Option<Vec<Seen>> {
    let lanes = status["lanes"].as_array()?.iter().map(|lane| {
        Some(Seen {
            lane: lane["lane"].as_str()?.to_owned(),
            workers: lane["workers"].as_u64()?,
            busy: lane["busy"].as_u64()?,
            queued: lane["queued"].as_u64()?,
        })
    });
    lanes.collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tst_2_10a_a_request_that_waits_beside_a_free_process_is_seen() {
        let lane = |busy: u64, queued: u64| {
            let status = json!({"lanes": [{"lane": "screen", "workers": 2, "busy": busy,
                "queued": queued, "queue_length": 60, "in_progress": busy + queued}]});
            lanes(&status).unwrap().remove(0)
        };
        let full = lane(2, 1);
        assert!(full.is_full() && !full.waits_for_nothing());
        let wrong = lane(1, 1);
        assert!(!wrong.is_full() && wrong.waits_for_nothing());
        let quiet = lane(2, 0);
        assert!(!quiet.is_full() && !quiet.waits_for_nothing());
        assert_eq!(lanes(&json!({"code": "ACC_INTERNAL"})), None);
    }
}
