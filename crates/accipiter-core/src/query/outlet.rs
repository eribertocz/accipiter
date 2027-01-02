//! What a delivery writes and its door reads: the items of the stream in order, up to
//! [`CHANNEL_CAPACITY`] waiting; the error that ends it, which waits for nobody; and how much of
//! it the client took (LIM-7.1, LIM-7.3).
//!
//! The error has a place of its own, so that a client that takes nothing never delays the end of
//! its request.

use std::sync::{Arc, OnceLock};

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_ports::ResultFacts;
use tokio::sync::{mpsc, watch};

use super::stream::ResultItem;

/// The batches held between the executor, the core and the door.
pub(super) const CHANNEL_CAPACITY: usize = 4;

/// What the two sides tell each other out of the order of the items.
#[derive(Debug, Default)]
struct Aside {
    /// The error that ended the delivery.
    error: watch::Sender<Option<ErrorDocument>>,
    /// The batches the client took, of those the door received; `None` until the door first tells,
    /// so that whoever stores a result without rows also ends it before its receipt exists.
    taken: watch::Sender<Option<u64>>,
    /// How many batches the delivery waits for the client to take, once it sent them all.
    awaited: watch::Sender<Option<u64>>,
    /// What the complete result is, told before its receipt.
    completed: OnceLock<Completed>,
}

/// What a complete result is.
#[derive(Debug, Clone)]
pub(super) struct Completed {
    pub(super) facts: ResultFacts,
    /// The `cache_key.key` of its plan.
    pub(super) cache_key: String,
    /// The version of the engine that computed it.
    pub(super) engine_version: String,
}

/// What a client that keeps the result receives next.
pub(super) enum Next {
    /// An item, or `None` after the last one.
    Item(Option<ResultItem>),
    /// Every batch was received: the receipt comes once the client tells that it took them.
    AllGiven,
}

/// The side of the delivery.
#[derive(Debug)]
pub(super) struct Outlet {
    items: mpsc::Sender<ResultItem>,
    aside: Arc<Aside>,
}

/// The side of the door.
#[derive(Debug)]
pub(super) struct Inlet {
    items: mpsc::Receiver<ResultItem>,
    aside: Arc<Aside>,
    /// The batches received.
    received: u64,
    /// Whether the last item was received.
    ended: bool,
}

/// The two sides of one delivery.
pub(super) fn outlet() -> (Outlet, Inlet) {
    let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let aside = Arc::new(Aside::default());
    let outlet = Outlet {
        items: sender,
        aside: Arc::clone(&aside),
    };
    let inlet = Inlet {
        items: receiver,
        aside,
        received: 0,
        ended: false,
    };
    (outlet, inlet)
}

impl Outlet {
    /// Where the batches are sent, in order.
    pub(super) const fn items(&self) -> &mpsc::Sender<ResultItem> {
        &self.items
    }

    /// Ends the delivery with `document`, which the door receives after the batches already sent,
    /// or at once if it asks ([`Inlet::failed`]).
    pub(super) fn fail(&self, document: ErrorDocument) {
        self.aside.error.send_replace(Some(document));
    }

    /// Ends the delivery with `receipt`: the result is complete, and `completed` is what it is.
    pub(super) async fn complete(&self, receipt: SignedReceipt, completed: Completed) {
        let _ = self.aside.completed.set(completed);
        // The client may have gone.
        let _ = self.items.send(ResultItem::Receipt(receipt)).await;
    }

    /// Ends the delivery because the request became `job`.
    pub(super) async fn moved(&self, job: Box<Job>) {
        // The client may have gone.
        let _ = self.items.send(ResultItem::Moved(job)).await;
    }

    /// Waits until the client took `batches` batches, which are all.
    pub(super) async fn taken(&self, batches: u64) {
        self.aside.awaited.send_replace(Some(batches));
        let mut taken = self.aside.taken.subscribe();
        // The sender lives as long as `self`, so the wait ends only with the batches.
        let _ = taken.wait_for(|taken| *taken >= Some(batches)).await;
    }

    /// Waits until the door received every item, or went away.
    pub(super) async fn received(&self) {
        let _ = self.items.reserve_many(CHANNEL_CAPACITY).await;
    }
}

impl Inlet {
    /// The next item, or `None` after the last one.
    pub(super) async fn next(&mut self) -> Option<ResultItem> {
        if self.ended {
            return None;
        }
        let item = tokio::select! {
            biased;
            item = self.items.recv() => item,
            error = failed(&self.aside) => Some(ResultItem::Error(error)),
        };
        let item = item.or_else(|| self.aside.error.borrow().clone().map(ResultItem::Error));
        match &item {
            Some(ResultItem::Batch(_) | ResultItem::Bytes(_)) => {
                self.received = self.received.saturating_add(1);
            }
            Some(ResultItem::Receipt(_)) => {}
            Some(ResultItem::Error(_) | ResultItem::Moved(_)) | None => self.ended = true,
        }
        item
    }

    /// As [`Inlet::next`], or that every batch was received while the receipt still waits for the
    /// client to take them.
    pub(super) async fn next_or_all_given(&mut self) -> Next {
        let aside = Arc::clone(&self.aside);
        let received = self.received;
        let mut awaited = aside.awaited.subscribe();
        tokio::select! {
            biased;
            item = self.next() => Next::Item(item),
            _ = awaited.wait_for(|awaited| *awaited == Some(received)) => Next::AllGiven,
        }
    }

    /// What the result is, once its receipt was received.
    pub(super) fn completed(&self) -> Option<Completed> {
        self.aside.completed.get().cloned()
    }

    /// Waits until the delivery failed, whatever still waits to be received, and gives its error.
    pub(super) async fn failed(&self) -> ErrorDocument {
        failed(&self.aside).await
    }

    /// The client took every batch received so far.
    pub(super) fn all_taken(&self) {
        self.aside.taken.send_replace(Some(self.received));
    }
}

/// Waits for the error that ends the delivery.
async fn failed(aside: &Aside) -> ErrorDocument {
    let mut error = aside.error.subscribe();
    loop {
        if let Some(document) = error.borrow_and_update().clone() {
            return document;
        }
        if error.changed().await.is_err() {
            // Never happens: `aside` holds the sender. Nothing else would come.
            std::future::pending::<()>().await;
        }
    }
}
