//! What a connection knows of each answer it did not end yet, and what is given back when its
//! client takes nothing of it (LIM-7.3).

use std::sync::Arc;

use accipiter_core::{MonotonicInstant, RequestPlace};
use tokio::sync::watch;

use crate::content::{Content, Left};

/// The answer to one request, from its headers.
#[derive(Default)]
pub(crate) struct Answer {
    /// Whether it was handed over whole, and its last bytes are still to be written.
    pub(crate) unwritten: bool,
    /// Since when its last frame waits for the client, over HTTP/2.
    pub(crate) waiting_since: Option<MonotonicInstant>,
    /// Whether its client took nothing of it for too long.
    pub(crate) slow: bool,
    /// Who is told so.
    pub(crate) told: Option<SlowClient>,
    /// Its place among the requests in progress and the simultaneous ones of its user, given back
    /// with it (LIM-10.1, LIM-4.3).
    pub(crate) place: Option<Arc<RequestPlace>>,
    /// What is left of it.
    pub(crate) content: Option<Content>,
}

impl Answer {
    /// Tells that the client takes nothing, and gives what the answer held, for the caller to drop
    /// it. The delivery of a request that still runs is told first, so that it is not taken for
    /// one whose client went away.
    pub(crate) fn tell(&mut self) -> GivenBack {
        self.slow = true;
        if let Some(told) = &self.told {
            told.0.send_replace(true);
        }
        let left = self.content.take().and_then(|content| content.give_up());
        GivenBack {
            _place: self.place.take(),
            _left: left,
        }
    }
}

/// What an answer that its client does not take held.
pub(crate) struct GivenBack {
    _place: Option<Arc<RequestPlace>>,
    _left: Option<Left>,
}

/// What tells the delivery of an answer that its client takes no data (LIM-7.3); kept in the
/// response until the connection takes it.
#[derive(Clone, Default)]
pub struct SlowClient(Arc<watch::Sender<bool>>);

impl SlowClient {
    /// Whether it was told.
    #[must_use]
    pub fn is_told(&self) -> bool {
        *self.0.borrow()
    }

    /// Ends once it is told.
    pub async fn told(&self) {
        // The sender lives as long as `self`.
        let _ = self.0.subscribe().wait_for(|told| *told).await;
    }
}

/// The place of a request among those in progress, kept in its response until the connection takes
/// it for as long as the answer lasts (LIM-10.1).
#[derive(Clone)]
pub struct HeldPlace(pub Arc<RequestPlace>);
