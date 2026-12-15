//! Running an exchange with an issuer without holding a thread that serves other requests
//! (IDN-4.6).

use tokio::runtime::Handle;

/// Runs `exchange`, which blocks for as long as an exchange with an issuer lasts, on a blocking
/// thread of the current runtime, and awaits its result: the task that awaits it holds no
/// thread meanwhile (IDN-4.6). Outside a runtime, `exchange` runs on the calling thread.
///
/// `None` when the exchange did not end: the runtime shut down before it ran, or it stopped
/// abnormally. The caller treats that as an exchange that failed.
pub(crate) async fn on_blocking_thread<R: Send + 'static>(
    exchange: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    match Handle::try_current() {
        Ok(runtime) => runtime.spawn_blocking(exchange).await.ok(),
        Err(_) => Some(exchange()),
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future as _;

    use super::*;

    #[test]
    fn idn_4_6_an_exchange_runs_inside_and_outside_a_runtime() {
        let outside = std::thread::current().id();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let inside = runtime.block_on(on_blocking_thread(|| std::thread::current().id()));
        assert_ne!(inside, Some(outside), "it runs on a blocking thread");
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut without = std::pin::pin!(on_blocking_thread(|| 7));
        assert_eq!(
            without.as_mut().poll(&mut context),
            std::task::Poll::Ready(Some(7))
        );
    }
}
