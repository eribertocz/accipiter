use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use accipiter_ports::{
    CancelledBy, FoundStatus, IssuerId, Lane, PortFuture, Scope, StoreError, Subject, TestClock,
    UserType, UtcTimestamp,
};

use super::*;

/// Keeps every status written.
#[derive(Default)]
struct Written(Mutex<Vec<RequestStatus>>);

impl RequestStatuses for Written {
    fn write<'a>(
        &'a self,
        _owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        self.0.lock().unwrap().push(status.clone());
        Box::pin(async { Ok(()) })
    }

    fn read<'a>(
        &'a self,
        _request_id: RequestId,
        _reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>> {
        Box::pin(async { Ok(None) })
    }

    fn mark_cancelled(
        &self,
        _request_id: RequestId,
        _by: CancelledBy,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }

    fn cancellation_mark(
        &self,
        _request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>> {
        Box::pin(async { Ok(None) })
    }
}

fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("alice".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

#[test]
fn api_6_1_progress_is_written_at_most_every_second_while_data_flows() {
    let written = Arc::new(Written::default());
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
    let request_id = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap();
    let mut progress = Progress::over(
        written.clone(),
        clock.clone(),
        request_id,
        RequestOwner::of(&identity()),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        progress.running().await;
        progress.delivered(1, 8).await;
        clock.advance(Duration::from_millis(999));
        progress.delivered(2, 16).await;
        clock.advance(Duration::from_millis(1));
        progress.delivered(3, 24).await;
        progress.delivered(4, 32).await;
        progress.end(RequestOutcome::Succeeded).await;
    });
    let counts: Vec<_> = written
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|status| (status.state.name(), status.rows_sent, status.bytes_sent))
        .collect();
    assert_eq!(
        counts,
        [("running", 0, 0), ("running", 3, 24), ("succeeded", 4, 32)]
    );
}
