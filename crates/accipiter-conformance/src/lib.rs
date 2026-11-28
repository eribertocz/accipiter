//! Test tooling: the conformance suite; never shipped.
//!
//! The runner reads every case of `conformance/` (CFS-2), checks it against the case format
//! (CFS-3) and runs it (CFS-6). In this version no function of the core exists, so a case that is
//! due fails and a case whose `since` is later than the workspace version is pending (CFS-4.4).
//!
//! - [`specification`]: the rules, the error codes and the workspace version the cases are
//!   checked against.
//! - [`discover`]: where the case files are.
//! - [`case`] and [`validate`]: the case format and its checks.
//! - [`run`]: the outcome of each case and the report.
//! - [`services`]: the test services a run needs.

#![forbid(unsafe_code)]

pub mod case;
pub mod discover;
pub mod run;
pub mod services;
pub mod specification;
pub mod validate;
pub mod version;
