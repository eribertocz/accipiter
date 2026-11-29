//! The interfaces between the core and each component, plus the clock and randomness.
//!
//! This crate holds the clock and randomness (ENG-2.7, ENG-4.2) and the generation of request
//! identifiers from them (REC-3.1). The interface of each component is added by the issue that
//! implements that component.

#![forbid(unsafe_code)]

mod clock;
mod randomness;
mod request_id;

pub use clock::{Clock, MonotonicInstant, SystemClock, TestClock, UtcTimestamp};
pub use randomness::{Randomness, RandomnessError, SeededRandomness, SystemRandomness};
pub use request_id::{RequestIdError, generate_request_id};
