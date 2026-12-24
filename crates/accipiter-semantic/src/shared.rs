//! A value that simultaneous requests share while it is computed, without holding the threads that
//! serve other requests.

use std::sync::{Arc, OnceLock};

use tokio::runtime;
use tokio::sync::OnceCell;

/// A value computed once, whoever asks for it first; `None` when it cannot be computed.
pub(crate) struct Shared<T> {
    computed: OnceLock<Option<T>>,
    /// That the computation on a blocking thread ended. It is apart from the value so that a
    /// request that goes away leaves its computation to those that come later.
    awaited: OnceCell<()>,
}

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self {
            computed: OnceLock::new(),
            awaited: OnceCell::new(),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Shared<T> {
    /// The value, computed by `compute` on this thread if nobody computed it before.
    pub(crate) fn now(&self, compute: impl FnOnce() -> Option<T>) -> Option<T> {
        self.computed.get_or_init(compute).clone()
    }

    /// The value, computed by `compute` on a blocking thread if nobody computed it before: who
    /// awaits it holds no thread meanwhile. Outside a runtime it is computed on this thread.
    pub(crate) async fn awaited(
        self: &Arc<Self>,
        compute: impl FnOnce() -> Option<T> + Send + 'static,
    ) -> Option<T> {
        if let Some(computed) = self.computed.get() {
            return computed.clone();
        }
        let Ok(runtime) = runtime::Handle::try_current() else {
            return self.now(compute);
        };
        let ended = self.awaited.get_or_try_init(|| {
            let shared = Arc::clone(self);
            runtime.spawn_blocking(move || {
                shared.now(compute);
            })
        });
        ended.await.ok()?;
        self.computed.get().cloned().flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    fn runtime() -> runtime::Runtime {
        runtime::Builder::new_current_thread().build().unwrap()
    }

    #[test]
    fn rec_6_1_who_waits_for_the_computation_holds_no_thread() {
        let shared = Arc::new(Shared::default());
        let (release, held) = mpsc::channel::<()>();
        runtime().block_on(async {
            let waiting = tokio::spawn({
                let shared = Arc::clone(&shared);
                async move {
                    let compute = move || held.recv().ok().map(|()| thread::current().id());
                    shared.awaited(compute).await
                }
            });
            // The only thread of the runtime goes on while the value is computed.
            tokio::task::yield_now().await;
            assert!(!waiting.is_finished());
            release.send(()).unwrap();
            let computed = waiting.await.unwrap().unwrap();
            assert_ne!(computed, thread::current().id());
        });
    }

    #[test]
    fn rec_6_1_a_request_that_goes_away_leaves_its_computation_to_the_next() {
        let shared = Arc::new(Shared::default());
        let (release, held) = mpsc::channel::<()>();
        runtime().block_on(async {
            let first = tokio::spawn({
                let shared = Arc::clone(&shared);
                async move { shared.awaited(move || held.recv().ok().map(|()| 1)).await }
            });
            tokio::task::yield_now().await;
            first.abort();
            assert!(first.await.unwrap_err().is_cancelled());
            release.send(()).unwrap();
            // A second computation would give 2, or be lost with the first one.
            while shared.computed.get().is_none() {
                tokio::task::yield_now().await;
            }
            assert_eq!(shared.awaited(|| Some(2)).await, Some(1));
        });
    }

    #[test]
    fn rec_6_1_a_value_that_cannot_be_computed_is_tried_once_also_without_a_runtime() {
        let shared: Arc<Shared<u8>> = Arc::default();
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut outside = std::pin::pin!(shared.awaited(|| None));
        assert!(outside.as_mut().poll(&mut context).is_ready());
        assert_eq!(shared.now(|| Some(1)), None);
    }
}
