//! The deliveries in progress, which an orderly stop waits for before it closes the audit log
//! (ADM-10.3, AUD-6.4): each runs in a task of its own and writes the end record of its request.

use tokio::sync::watch;

/// How many deliveries are in progress.
#[derive(Debug, Default)]
pub(super) struct Deliveries(watch::Sender<usize>);

impl Deliveries {
    /// Counts one more delivery until the returned value is dropped.
    pub(super) fn begin(&self) -> DeliveryInProgress {
        self.0.send_modify(|count| *count = count.saturating_add(1));
        DeliveryInProgress(self.0.clone())
    }

    /// Ends once no delivery is in progress.
    async fn ended(&self) {
        let _ = self.0.subscribe().wait_for(|count| *count == 0).await;
    }
}

/// One delivery in progress.
#[derive(Debug)]
pub(super) struct DeliveryInProgress(watch::Sender<usize>);

impl Drop for DeliveryInProgress {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count = count.saturating_sub(1));
    }
}

impl super::QueryPath {
    /// Ends once every started request wrote its end record: a stop of the program closes the
    /// audit log after it (ADM-10.3).
    pub async fn deliveries_ended(&self) {
        self.deliveries.ended().await;
    }
}
