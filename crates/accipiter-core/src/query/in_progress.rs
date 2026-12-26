//! The requests in progress in the main process, from their headers to the last byte of their
//! answer: how many there may be, and the places kept for the operation and administration
//! functions, the lane `emergency` (LIM-10, LIM-2.7).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{ConcurrencySlot, Identity, Lane, LimitedUser};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{AdminReceived, DiscoverReceived, QueryPath, Received, failures};

/// The lane of the operation and administration functions, which has no worker process (LIM-2.7).
const EMERGENCY: &str = "emergency";

/// The operation and administration functions that run at once **[Default]** (LIM-2.7).
const EMERGENCY_PLACES: usize = 64;

/// The places, over the maximum, of the requests to those functions whose token is not validated
/// yet **[Default]** (LIM-10.2).
const UNIDENTIFIED_PLACES: usize = 64;

/// The seconds after which a request refused for the overload is sent again **[Default]**
/// (LIM-10.1).
const RETRY_AFTER_SECONDS: u64 = 1;

/// What the clients of a replica may take of its main process (LIM-7.3, LIM-10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientLimits {
    /// The most requests in progress at once, `max_in_flight_requests`.
    pub max_in_flight_requests: u32,
    /// How long a client may take no data while there is some for it,
    /// `slow_client_idle_seconds`.
    pub slow_client_idle: Duration,
    /// How long, in all, an execution waits for a client before its batches go to the spool, over
    /// what the bytes handed to it earn (LIM-7.1). No configuration changes it.
    pub grace: Duration,
}

impl Default for ClientLimits {
    /// The values without a configuration: 2000 requests and 60 seconds **[Default]**, and a
    /// quarter of a second of grace: more than a pause of a client that keeps up, and little for
    /// a worker process.
    fn default() -> Self {
        Self {
            max_in_flight_requests: 2000,
            slow_client_idle: Duration::from_mins(1),
            grace: Duration::from_millis(250),
        }
    }
}

/// The places of the requests in progress of a replica.
#[derive(Debug)]
pub(super) struct Places {
    limits: ClientLimits,
    /// Those of every request.
    any: Arc<Semaphore>,
    /// Those that only the requests to the functions of the lane `emergency` take, over the
    /// maximum.
    unidentified: Arc<Semaphore>,
    /// Those of the functions of the lane `emergency` that run.
    emergency: Arc<Semaphore>,
    /// Shared by the place of each request counted, so that its owners are those requests.
    counted: Arc<()>,
}

impl Places {
    /// The places of `limits`.
    pub(super) fn new(limits: ClientLimits) -> Self {
        let maximum = usize::try_from(limits.max_in_flight_requests).unwrap_or(usize::MAX);
        let any = maximum.min(Semaphore::MAX_PERMITS);
        Self {
            limits,
            any: Arc::new(Semaphore::new(any)),
            unidentified: Arc::new(Semaphore::new(UNIDENTIFIED_PLACES)),
            emergency: Arc::new(Semaphore::new(EMERGENCY_PLACES)),
            counted: Arc::default(),
        }
    }

    /// The requests in progress now, but the health checks (LIM-10.2).
    pub(super) fn in_progress(&self) -> u64 {
        let owners = Arc::strong_count(&self.counted);
        u64::try_from(owners.saturating_sub(1)).unwrap_or(u64::MAX)
    }
}

/// What a request asks, as far as its path and its method tell before it is identified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// A health check, which is never refused nor counted (LIM-10.2).
    Health,
    /// A route that may be a function of the lane `emergency` (LIM-2.7).
    Operation,
    /// Any other.
    Other,
}

/// The place of one request in progress, given back when it is dropped: a door keeps it until the
/// last byte of the answer (LIM-10.1).
#[derive(Debug)]
pub struct RequestPlace {
    emergency: Arc<Semaphore>,
    /// Counts the request as long as the place; `None` for a health check.
    _counted: Option<Arc<()>>,
    /// Its permit: `None` for a health check.
    permit: Mutex<Option<OwnedSemaphorePermit>>,
    /// Its slot among the simultaneous requests of its user.
    slot: AnswerSlot,
}

/// Where a request leaves its slot among the simultaneous requests of its user, for its answer to
/// hold until its last byte (LIM-4.3). It belongs to the [`RequestPlace`] of the request: once
/// that is given back it keeps nothing, whoever still has a copy.
#[derive(Debug, Clone, Default)]
pub(super) struct AnswerSlot(Arc<Mutex<Kept>>);

#[derive(Debug, Default)]
enum Kept {
    /// The request has no slot yet.
    #[default]
    Nothing,
    /// The slot of the request.
    Slot { _held: Arc<ConcurrencySlot> },
    /// The place of the request was given back.
    GivenBack,
}

impl AnswerSlot {
    /// Keeps `slot` until the place is given back.
    pub(super) fn keep(&self, slot: Arc<ConcurrencySlot>) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*kept, Kept::GivenBack) {
            *kept = Kept::Slot { _held: slot };
        }
    }

    fn give_back(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Kept::GivenBack;
    }
}

impl RequestPlace {
    /// Changes the place for one of the lane `emergency`; `false` when none is free.
    fn take_emergency(&self) -> bool {
        let Ok(place) = Arc::clone(&self.emergency).try_acquire_owned() else {
            return false;
        };
        *self.permit.lock().unwrap_or_else(PoisonError::into_inner) = Some(place);
        true
    }
}

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.slot.give_back();
    }
}

impl Received {
    /// The same request, whose answer holds `place`: its slot among the simultaneous requests of
    /// its user is counted until the place is given back, and at least until the request ends
    /// (LIM-4.3). Without a place, it is counted until the request ends.
    #[must_use]
    pub fn answered_in(mut self, place: &RequestPlace) -> Self {
        self.answer_slot = Some(place.slot.clone());
        self
    }
}

impl DiscoverReceived {
    /// As [`Received::answered_in`].
    #[must_use]
    pub fn answered_in(mut self, place: &RequestPlace) -> Self {
        self.received = self.received.answered_in(place);
        self
    }
}

impl QueryPath {
    /// The limits of the clients of this replica.
    #[must_use]
    pub const fn client_limits(&self) -> ClientLimits {
        self.places.limits
    }

    /// A place for a request of `kind` whose headers arrived, before any other work. `None` is the
    /// answer [`QueryPath::overloaded`] (LIM-10.1).
    #[must_use]
    pub fn enter(&self, kind: RequestKind) -> Option<RequestPlace> {
        let places = &self.places;
        let of_any = || Arc::clone(&places.any).try_acquire_owned().ok();
        let more = || Arc::clone(&places.unidentified).try_acquire_owned().ok();
        let place = match kind {
            RequestKind::Health => None,
            RequestKind::Operation => Some(of_any().or_else(more)?),
            RequestKind::Other => Some(of_any()?),
        };
        Some(RequestPlace {
            emergency: Arc::clone(&places.emergency),
            _counted: (kind != RequestKind::Health).then(|| Arc::clone(&places.counted)),
            permit: Mutex::new(place),
            slot: AnswerSlot::default(),
        })
    }

    /// `ACC_LIM_OVERLOADED` for the request `request_id`, with when to retry (LIM-10.1).
    #[must_use]
    pub fn overloaded(request_id: accipiter_contracts::RequestId) -> ErrorDocument {
        let error = AccipiterError::new(ErrorCode::LimOverloaded, request_id);
        let error = error.with_retry_after_seconds(RETRY_AFTER_SECONDS);
        failures::document(error, request_id)
    }

    /// Admits `received`, a function of the lane `emergency` that `identity` may call: its
    /// `place` changes for one of that lane, and the user is counted there with the general
    /// limits (LIM-2.7). A refusal is recorded, since the identity is known.
    ///
    /// # Errors
    ///
    /// `ACC_LIM_OVERLOADED` when every place of the lane is taken, and the code of the limit of
    /// the user that refused.
    pub async fn admit_emergency(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        place: &RequestPlace,
    ) -> Result<(), Box<ErrorDocument>> {
        let refusal = if place.take_emergency() {
            let user = LimitedUser::new(
                identity.issuer_id.clone(),
                identity.subject.clone(),
                Lane::new(EMERGENCY.to_owned()),
            );
            let limits = &self.components.limits;
            let admitted = limits
                .admit_rate(&user)
                .and_then(|()| limits.admit_concurrent(&user));
            match admitted {
                Ok(slot) => {
                    place.slot.keep(Arc::new(slot));
                    return Ok(());
                }
                Err(rejection) => {
                    let document = failures::limit(rejection, received.request_id);
                    (rejection.code(), document)
                }
            }
        } else {
            let document = Self::overloaded(received.request_id);
            (ErrorCode::LimOverloaded, document)
        };
        let (code, document) = refusal;
        self.record_admin_rejected(received, Some(identity), code)
            .await;
        Err(Box::new(document))
    }
}
