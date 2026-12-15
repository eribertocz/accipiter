//! Waiting for an issuer without holding a thread that serves other requests (IDN-4.6).

use tokio::runtime::{Handle, RuntimeFlavor};

/// Runs `wait`, which may block for as long as an exchange with an issuer lasts.
///
/// On a thread of a multi-thread runtime, the runtime first hands the other tasks of this thread
/// to another one, so they run while `wait` blocks (IDN-4.6). Outside a runtime, or on a
/// current-thread runtime, which has no other thread to hand them to, `wait` simply runs.
pub(crate) fn off_the_async_threads<R>(wait: impl FnOnce() -> R) -> R {
    match Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(wait)
        }
        _ => wait(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_4_6_a_wait_runs_outside_a_runtime_and_on_a_current_thread_runtime() {
        assert_eq!(off_the_async_threads(|| 1), 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        assert_eq!(runtime.block_on(async { off_the_async_threads(|| 2) }), 2);
    }

    #[test]
    fn idn_4_6_a_wait_runs_on_a_multi_thread_runtime_in_a_task_and_in_block_on() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let task = runtime.spawn(async { off_the_async_threads(|| 3) });
        assert_eq!(runtime.block_on(task).unwrap(), 3);
        assert_eq!(runtime.block_on(async { off_the_async_threads(|| 4) }), 4);
    }
}
