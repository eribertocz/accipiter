//! The interfaces between the core and each component, plus the clock and randomness.
//!
//! In 0.1.0 this crate holds only the clock and randomness (ENG-2.7, ENG-4.2). The interface of
//! each component is added by the issue that implements that component.

#![forbid(unsafe_code)]

mod clock;
mod randomness;

pub use clock::{Clock, MonotonicInstant, SystemClock, TestClock, UtcTimestamp};
pub use randomness::{Randomness, SeededRandomness};
