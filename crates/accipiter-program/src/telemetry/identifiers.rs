//! The trace and span identifiers, drawn from the injected randomness (ENG-4.2).
//!
//! The generator of `opentelemetry_sdk` reads its own random source; this one replaces it, so
//! that the same randomness gives the same identifiers (ENG-4.1).

use std::fmt;
use std::sync::Arc;

use accipiter_core::Randomness;
use opentelemetry::trace::{SpanId, TraceId};
use opentelemetry_sdk::trace::IdGenerator;

/// Draws every trace and span identifier from a [`Randomness`].
#[derive(Clone)]
pub struct PortIdGenerator {
    randomness: Arc<dyn Randomness>,
}

impl fmt::Debug for PortIdGenerator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PortIdGenerator")
            .finish_non_exhaustive()
    }
}

impl PortIdGenerator {
    /// A generator that reads `randomness`.
    pub fn new(randomness: Arc<dyn Randomness>) -> Self {
        Self { randomness }
    }

    /// `N` random bytes; all zero, the invalid identifier, when the randomness fails, so that
    /// the item is not exported rather than given a predictable identifier.
    fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut buffer = [0; N];
        if self.randomness.fill(&mut buffer).is_err() {
            buffer = [0; N];
        }
        buffer
    }
}

impl IdGenerator for PortIdGenerator {
    fn new_trace_id(&self) -> TraceId {
        TraceId::from_bytes(self.bytes())
    }

    fn new_span_id(&self) -> SpanId {
        SpanId::from_bytes(self.bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_core::SeededRandomness;

    #[test]
    fn eng_4_2_the_same_randomness_gives_the_same_identifiers() {
        let first = PortIdGenerator::new(Arc::new(SeededRandomness::new(7)));
        let second = PortIdGenerator::new(Arc::new(SeededRandomness::new(7)));
        assert_eq!(first.new_trace_id(), second.new_trace_id());
        assert_eq!(first.new_span_id(), second.new_span_id());
        assert_ne!(first.new_trace_id(), TraceId::INVALID);
    }
}
