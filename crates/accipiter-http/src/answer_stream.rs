//! The chunks of a streamed answer between the task that makes them and the connection that sends
//! them.

mod queue;

use std::fmt;

pub use queue::{Queue, QueueBody};

/// The stream was cut after data left (API-3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut;

impl fmt::Display for Cut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the result failed after data was sent")
    }
}

impl std::error::Error for Cut {}
