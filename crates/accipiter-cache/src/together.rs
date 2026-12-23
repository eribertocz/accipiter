//! Waiting for a few readings at once.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

/// What each of `futures` gives, in their order, all of them in progress at the same time.
pub(crate) async fn together<F: Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut waiting: Vec<Pin<Box<F>>> = futures.map(Box::pin).collect();
    let mut given: Vec<Option<F::Output>> = waiting.iter().map(|_| None).collect();
    poll_fn(|context| {
        let pending = waiting.iter_mut().zip(&mut given);
        let mut all = true;
        for (future, given) in pending.filter(|(_, given)| given.is_none()) {
            match future.as_mut().poll(context) {
                Poll::Ready(output) => *given = Some(output),
                Poll::Pending => all = false,
            }
        }
        if all { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    given.into_iter().flatten().collect()
}
