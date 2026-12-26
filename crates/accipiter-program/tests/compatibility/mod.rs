//! Helpers of the coexistence test of ADM-8.3 and TST-2.14: its inputs, the real stores, the
//! replicas it runs and the HTTP exchanges it makes with them.

pub mod cached;
pub mod http;
pub mod inputs;
pub mod lake;
#[cfg(unix)]
pub mod queued;
pub mod replica;
pub mod run;
pub mod shared_state;
pub mod stores;

use std::future::Future;

/// Runs `future` to its end on a runtime of its own.
pub fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// The value of the variable `name`, which the `object-storage` job sets.
pub fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}
