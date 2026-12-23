//! A pinned version that no longer exists at stage 7 (`ACC_EXD_VERSION_EXPIRED`, EXD-4.7): for a
//! request with a ticket, `ACC_SES_PINNED_STATE_GONE` (SES-7.4); for a request without one, a
//! single retry with the most recent state, while no data has left toward the client and the
//! publication offered is not the one it pinned (SES-7.5).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{ExecutionFailure, PublicationState, RequestOutcome, ResultFingerprinter};
use tokio::sync::mpsc;

use super::super::admission::{self, Admitted, Attempt};
use super::super::sharing::Failure;
use super::super::stream::ResultItem;
use super::super::timings::StageTimings;
use super::super::{DataComponents, Received, records};

/// What follows a failed execution of an attempt.
pub(super) enum Expiry {
    /// The attempt ends with `ACC_EXD_VERSION_EXPIRED` and the request is retried (SES-7.5).
    Retry,
    /// The attempt ends with this failure.
    Keep(Failure),
}

/// What follows `failure`, of the execution `started` obtained its result from; `sent` says
/// whether data has left toward the client.
pub(super) fn after_expiry(
    components: &DataComponents,
    started: &Admitted,
    sent: bool,
    failure: Failure,
) -> Expiry {
    if !is_version_expired(&failure) {
        return Expiry::Keep(failure);
    }
    if started.pinned.session_id.is_some() {
        return Expiry::Keep(Failure::code(ErrorCode::SesPinnedStateGone));
    }
    let replaced = match components.publication.current() {
        PublicationState::Adopted(current) => current.manifest_id() != &started.pinned.manifest_id,
        PublicationState::None => false,
    };
    if started.retriable && !sent && replaced {
        Expiry::Retry
    } else {
        Expiry::Keep(failure)
    }
}

/// Whether the executor reported that a pinned version no longer exists (EXD-4.7).
const fn is_version_expired(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Execution(
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired)
                | ExecutionFailure::Engine {
                    code: ErrorCode::ExdVersionExpired,
                    ..
                }
        )
    )
}

/// The retry of `previous` (SES-7.5): stages 4 to 6 and a start record again, with the same
/// `request_id`, identity and turn of stage 3, pinning the active model and the publication
/// offered now. The retry times its own stages afresh, so that its end record holds only the
/// stages it ran again, from `pin` (AUD-3.5b). A retry that fails ends the request with its own
/// code, sent through `items` and recorded; there is no second retry.
///
/// # Errors
///
/// The outcome of the request when the retry fails before it executes. The retry hands the door
/// the columns of its own plan, since no data, not even a header of columns, has left.
pub(super) async fn readmit(
    components: &Arc<DataComponents>,
    previous: &Admitted,
    items: &mpsc::Sender<ResultItem>,
) -> Result<(Admitted, Box<dyn ResultFingerprinter>), RequestOutcome> {
    let received = &Received {
        timings: StageTimings::default(),
        ..previous.received.clone()
    };
    let mut context = records::context(received, Some(&previous.identity));
    let prepared = admission::prepare(
        components,
        received,
        &previous.identity,
        &previous.question,
        &mut context,
        Attempt::Retry,
    )
    .await;
    let refusal = match prepared {
        Ok(next) => return Ok(next),
        Err(refusal) => refusal,
    };
    let _ = components
        .audit
        .record(&refusal.record(received, context))
        .await;
    let document = *refusal.document;
    let _ = items.send(ResultItem::Error(document.clone())).await;
    Err(RequestOutcome::Failed(Box::new(document)))
}
