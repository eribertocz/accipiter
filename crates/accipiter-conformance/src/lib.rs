//! Test tooling: the conformance suite; never shipped.
//!
//! The runner reads every case of `conformance/` (CFS-2), checks it against the case format
//! (CFS-3), and runs each one that is due against the program of this commit, from outside
//! (CFS-1.3, CFS-6). A case whose `since` is later than the workspace version is pending.
//!
//! - [`specification`]: the rules, the error codes and the workspace version the cases are
//!   checked against.
//! - [`discover`]: where the case files are.
//! - [`mod@case`], [`functions`] and [`validate`]: the case format and its checks, with the CSV
//!   files of [`csv`] and the instants of [`clock`].
//! - [`run`]: the outcome of each case and the report.
//! - [`live`]: the replica a case runs against, the translation to each door and the actions of
//!   the test environment.
//! - [`check`] and [`select`]: the comparison of an answer with what its step expects, and the
//!   values that later steps take from it.
//!
//! The program under test has the clock of the case (CFS-3.11). It is built for the suite by
//! `scripts/ci/conformance_program.py`, from the sources of this commit with
//! `clock/injected.rs` in the place of the real clock; the released program has no such clock.
//!
//! A case whose `since` is later than the workspace version is pending (CFS-4.4):
//!
//! ```
//! use accipiter_conformance::version::Version;
//!
//! let since = Version::parse("0.6.0").unwrap();
//! let workspace = Version::parse("0.5.0").unwrap();
//! assert!(since > workspace);
//! assert_eq!(Version::parse("0.06.0"), None);
//! ```

#![forbid(unsafe_code)]

pub mod case;
pub mod check;
pub mod clock;
pub mod csv;
pub mod discover;
pub mod failure;
pub mod functions;
pub mod live;
pub mod run;
pub mod select;
pub mod specification;
pub mod validate;
pub mod version;
