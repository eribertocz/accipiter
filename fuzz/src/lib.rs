//! What each target of garbage requests does with its input (TST-2.13). A target feeds the bytes it
//! is given to one entry of Accipiter, in process. The run stops when the process does, when an
//! input takes too long, or through [`forbid`], when the answer is one that TST-2.13 forbids.
//!
//! `scripts/ci/fuzz.py` runs the targets and reads what they say.

#![forbid(unsafe_code)]

mod access_token;
mod answers;
mod api_request;
mod mcp_request;
mod mergus_manifest;
mod session_ticket;
mod signing;

pub use access_token::access_token;
pub use api_request::api_request;
pub use mcp_request::mcp_request;
pub use mergus_manifest::mergus_manifest;
pub use session_ticket::session_ticket;

#[allow(
    dead_code,
    unused_imports,
    reason = "the targets use only part of the helpers of the tests"
)]
mod helpers {
    include!(concat!(env!("OUT_DIR"), "/helpers.rs"));
}

/// The code that no garbage may obtain.
const INTERNAL: &str = "ACC_INTERNAL";

/// Stops the target: its answer is one that TST-2.13 forbids. `scripts/ci/fuzz.py` reads
/// `finding`, which is always in the same words and never holds a part of the input.
fn forbid(finding: &str) -> ! {
    panic!("TST-2.13 forbids: {finding}")
}

/// Stops the target when `code`, the code of a rejection, is the one that no garbage may obtain.
fn check_code(code: &str) {
    if code == INTERNAL {
        forbid("the answer is ACC_INTERNAL");
    }
}

/// A current-thread runtime, for the calls that wait for nothing outside the process.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime without input or output starts")
}
