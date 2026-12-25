//! The time limits of one connection (API-2.12).
//!
//! Each connection has an [`Activity`]: the requests it is answering, and whether it must be
//! closed. Before its first request, the connection waits for the headers of a request at most
//! [`HEADERS_LIMIT`] from its start. After a response, while it answers no other request, it
//! waits for the headers of a new request at most [`IDLE_LIMIT`] from the end of that response,
//! on HTTP/1.1 and HTTP/2 alike. The body of a request is read at most [`BODY_LIMIT`] after its
//! headers. Past a limit, [`Activity::expired`] ends, and
//! the server drops the connection: it is closed without a response.
//!
//! It also knows what waits for its client (LIM-7.3): the bytes that the transport does not take,
//! and over HTTP/2 the frame of an answer whose stream has no room. The time of a client that
//! takes no data runs only meanwhile, by the injected clock. Past it, each answer the client does
//! not take is told so, and its request is cancelled; the connection is closed once every open
//! answer is one of them.

use std::collections::BTreeMap;
use std::future::{Future, pending, poll_fn};
use std::io;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;

use accipiter_core::{Clock, MonotonicInstant, RequestPlace};
use tokio::sync::{Notify, watch};

/// The time the TLS handshake of a connection may take (API-2.12) **[Default]**.
pub(crate) const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);

/// The time the headers of the first request of a connection may take, from the start of the
/// connection (API-2.12) **[Default]**.
pub(crate) const HEADERS_LIMIT: Duration = Duration::from_secs(10);

/// The time the body of a request may take, from the end of its headers (API-2.12)
/// **[Default]**.
pub(crate) const BODY_LIMIT: Duration = Duration::from_secs(30);

/// The time the headers of a new request may take after a response, while the connection
/// answers no other request (API-2.12) **[Default]**.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(60);

/// How often a connection looks at how long its client has taken no data.
const SLOW_CLIENT_CHECK: Duration = Duration::from_secs(1);

/// The requests of one connection, and whether it must be closed.
pub(crate) struct Activity {
    state: Mutex<State>,
    changed: Notify,
    clock: Arc<dyn Clock>,
    /// How long a client may take no data while there is some for it (LIM-7.3).
    slow_client_idle: Duration,
}

/// What [`Activity`] knows of its connection.
#[derive(Default)]
struct State {
    /// The requests received and not yet answered to their end, by their order.
    open: BTreeMap<u64, Answer>,
    /// The order of the next request.
    next: u64,
    /// The request that the connection waits for, without open ones.
    awaited: Awaited,
    /// Whether a limit was passed.
    closing: bool,
    /// Whether the last HTTP/1.1 request was answered, or given up, before its whole body was
    /// read.
    body_left_unread: bool,
    /// Since when the transport takes nothing of what there is to send.
    blocked_since: Option<MonotonicInstant>,
    /// Whether the connection already looks at how long its client has taken no data.
    checking: bool,
}

/// A request that did not arrive yet.
#[derive(Clone, Copy, Default)]
enum Awaited {
    /// The first one of its connection.
    #[default]
    First,
    /// One after a response.
    Next,
}

impl Awaited {
    /// How long its headers may take.
    const fn limit(self) -> Duration {
        match self {
            Self::First => HEADERS_LIMIT,
            Self::Next => IDLE_LIMIT,
        }
    }
}

impl State {
    /// Whether its client takes none of the open answers.
    fn is_given_up(&self) -> bool {
        !self.open.is_empty() && self.open.values().all(|answer| answer.slow)
    }
}

/// The answer to one request, from its headers.
#[derive(Default)]
struct Answer {
    /// Whether it was handed over whole, and its last bytes are still to be written.
    unwritten: bool,
    /// Since when its last frame waits for the client, over HTTP/2.
    waiting_since: Option<MonotonicInstant>,
    /// Whether its client took nothing of it for too long.
    slow: bool,
    /// Who is told so.
    told: Option<SlowClient>,
    /// Its place among the requests in progress, given back with it (LIM-10.1).
    place: Option<Arc<RequestPlace>>,
}

impl Answer {
    /// Tells that the client takes nothing.
    fn tell(&mut self) {
        self.slow = true;
        if let Some(told) = &self.told {
            told.0.send_replace(true);
        }
    }
}

/// What tells the delivery of an answer that its client takes no data (LIM-7.3); kept in the
/// response until the connection takes it.
#[derive(Clone, Default)]
pub(crate) struct SlowClient(Arc<watch::Sender<bool>>);

impl SlowClient {
    /// Whether it was told.
    pub(crate) fn is_told(&self) -> bool {
        *self.0.borrow()
    }

    /// Ends once it is told.
    pub(crate) async fn told(&self) {
        // The sender lives as long as `self`.
        let _ = self.0.subscribe().wait_for(|told| *told).await;
    }
}

/// What the connection waits for, given its [`State`].
enum Waiting {
    /// Nothing: a limit was passed.
    Closed,
    /// Its client, which has data to take.
    Client,
    /// The end of its open requests, without a limit.
    Responses,
    /// A request, at most this long.
    Request(Duration),
}

impl Activity {
    /// The activity of a new connection, whose client may take no data for `slow_client_idle` by
    /// `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>, slow_client_idle: Duration) -> Self {
        Self {
            state: Mutex::default(),
            changed: Notify::new(),
            clock,
            slow_client_idle,
        }
    }

    /// The state, even after a panic of another thread that held it.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that a request was received, until the returned guard is dropped: at
    /// the end of its response, or when it is given up. `multiplexed` tells whether others share
    /// its connection at once, as over HTTP/2.
    pub(crate) fn begin(self: &Arc<Self>, multiplexed: bool) -> OpenRequest {
        let mut state = self.state();
        let order = state.next;
        state.next = order.saturating_add(1);
        state.open.insert(order, Answer::default());
        drop(state);
        self.changed.notify_one();
        OpenRequest {
            activity: Arc::clone(self),
            order,
            multiplexed,
        }
    }

    /// Notes what the transport answered to a write: that it takes nothing, or that the client
    /// took something.
    pub(crate) fn wrote(&self, written: &Poll<io::Result<usize>>) {
        let mut state = self.state();
        if written.is_ready() {
            state.blocked_since = None;
        } else if state.blocked_since.is_none() {
            state.blocked_since = Some(self.clock.now_monotonic());
            self.check_from_now(state);
        }
    }

    /// Notes that everything handed over was written: the HTTP/1.1 answers handed over whole
    /// ended.
    pub(crate) fn flushed(&self) {
        let mut state = self.state();
        let before = state.open.len();
        state.open.retain(|_, answer| !answer.unwritten);
        if state.open.len() < before {
            state.awaited = Awaited::Next;
            drop(state);
            self.changed.notify_one();
        }
    }

    /// Wakes the connection, unless it already looks at its client.
    fn check_from_now(&self, state: MutexGuard<'_, State>) {
        let checking = state.checking;
        drop(state);
        if !checking {
            self.changed.notify_one();
        }
    }

    /// Notes that the connection must be closed without a response, and never returns: the
    /// server drops the request with its connection (API-2.12).
    pub(crate) async fn abandon<T>(&self) -> T {
        self.state().closing = true;
        self.changed.notify_one();
        pending().await
    }

    /// Notes whether the body of the last HTTP/1.1 request was left unread when it was dropped.
    pub(crate) fn note_body_left_unread(&self, unread: bool) {
        self.state().body_left_unread = unread;
    }

    /// Whether the body of the last HTTP/1.1 request was not read whole, so that its client may
    /// still be sending it.
    pub(crate) fn body_left_unread(&self) -> bool {
        self.state().body_left_unread
    }

    /// What the connection waits for now.
    fn waiting(&self) -> Waiting {
        let mut state = self.state();
        let waits = |answer: &Answer| answer.waiting_since.is_some() && !answer.slow;
        state.checking = state.blocked_since.is_some() || state.open.values().any(waits);
        if state.closing || state.is_given_up() {
            Waiting::Closed
        } else if state.checking {
            Waiting::Client
        } else if !state.open.is_empty() {
            Waiting::Responses
        } else {
            Waiting::Request(state.awaited.limit())
        }
    }

    /// Tells the answers whose client took nothing for too long, and whether the connection must
    /// be closed: it takes nothing at all, or none of its answers (LIM-7.3).
    fn is_slow(&self) -> bool {
        let now = self.clock.now_monotonic();
        let slow = |since: Option<MonotonicInstant>| {
            since.is_some_and(|since| now.duration_since(since) >= self.slow_client_idle)
        };
        let mut state = self.state();
        let blocked = slow(state.blocked_since);
        for answer in state.open.values_mut() {
            if blocked || (slow(answer.waiting_since) && !answer.slow) {
                answer.tell();
            }
        }
        blocked || state.is_given_up()
    }

    /// Ends when the connection passes a limit of API-2.12, or its client takes no data
    /// (LIM-7.3).
    pub(crate) async fn expired(&self) {
        loop {
            let changed = self.changed.notified();
            match self.waiting() {
                Waiting::Closed => return,
                Waiting::Client => {
                    first_of(tokio::time::sleep(SLOW_CLIENT_CHECK), changed).await;
                    if self.is_slow() {
                        return;
                    }
                }
                Waiting::Responses => changed.await,
                Waiting::Request(limit) => {
                    if first_of(tokio::time::sleep(limit), changed).await == First::Left {
                        return;
                    }
                }
            }
        }
    }
}

/// A request received on a connection and not yet answered to its end.
pub(crate) struct OpenRequest {
    activity: Arc<Activity>,
    order: u64,
    /// Whether other requests share the connection at once.
    multiplexed: bool,
}

impl OpenRequest {
    /// Whether other requests share the connection at once.
    pub(crate) const fn is_multiplexed(&self) -> bool {
        self.multiplexed
    }

    /// Notes that the answer begins: who is told that its client takes nothing, and its place
    /// among the requests in progress.
    pub(crate) fn answers(&self, told: Option<SlowClient>, place: Option<Arc<RequestPlace>>) {
        if let Some(answer) = self.activity.state().open.get_mut(&self.order) {
            answer.told = told;
            answer.place = place;
        }
    }

    /// Notes that the client took every frame before, and whether one more was handed over and
    /// waits for it.
    pub(crate) fn handed(&self, one_more: bool) {
        let now = one_more.then(|| self.activity.clock.now_monotonic());
        let mut state = self.activity.state();
        if let Some(answer) = state.open.get_mut(&self.order) {
            answer.waiting_since = now;
        }
        if one_more {
            self.activity.check_from_now(state);
        }
    }
}

impl Drop for OpenRequest {
    fn drop(&mut self) {
        let mut state = self.activity.state();
        if self.multiplexed {
            state.open.remove(&self.order);
            state.awaited = Awaited::Next;
        } else if let Some(answer) = state.open.get_mut(&self.order) {
            // Its last bytes are written by the same task, which then flushes the transport.
            answer.unwritten = true;
        }
        drop(state);
        self.activity.changed.notify_one();
    }
}

/// Which of two futures ended first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum First {
    /// The first one.
    Left,
    /// The second one.
    Right,
}

/// Waits for the first of `left` and `right` to end, and drops the other; `left` is polled
/// first.
pub(crate) async fn first_of(
    left: impl Future<Output = ()>,
    right: impl Future<Output = ()>,
) -> First {
    let mut left = pin!(left);
    let mut right = pin!(right);
    poll_fn(|context| {
        if left.as_mut().poll(context).is_ready() {
            return Poll::Ready(First::Left);
        }
        right.as_mut().poll(context).map(|()| First::Right)
    })
    .await
}
