//! The spans alive in the subscriber, and the span each thread is in.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::SystemTime;

use opentelemetry::trace::SpanContext;
use opentelemetry_sdk::trace::Span as ExportedSpan;

use super::fields::Fields;

/// One span: its fields, how many handles refer to it, and the span exported for
/// it, if any.
#[derive(Debug)]
pub struct SpanRecord {
    /// The kept fields, with the `request_id` of its parent when it has none of its own.
    pub fields: Fields,
    /// How many handles refer to it; it closes at zero.
    pub references: usize,
    /// The exported span, when it is exported.
    pub exported: Option<Exported>,
}

/// The exported span of a span.
#[derive(Debug)]
pub enum Exported {
    /// It does not exist yet, because a parent may still be named for it: it begins to exist with
    /// its first child or log record, or at its end.
    Waiting {
        /// Its name.
        name: &'static str,
        /// When it started.
        started: Option<SystemTime>,
        /// The parent named so far.
        parent: Option<SpanContext>,
    },
    /// It exists.
    Open {
        /// The span.
        span: Box<ExportedSpan>,
        /// Its context, for its children and its log records.
        context: SpanContext,
    },
}

/// The spans by identifier, and the stack of entered spans of each thread.
#[derive(Debug, Default)]
pub struct SpanTable {
    records: Mutex<HashMap<u64, SpanRecord>>,
    stacks: Mutex<HashMap<ThreadId, Vec<u64>>>,
    next: Mutex<u64>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SpanTable {
    /// Stores `record` under a new identifier, never zero, and returns it.
    pub fn insert(&self, record: SpanRecord) -> u64 {
        let mut next = locked(&self.next);
        *next = next.saturating_add(1);
        let identifier = *next;
        locked(&self.records).insert(identifier, record);
        identifier
    }

    /// Runs `action` on the span `identifier`, if it is alive.
    pub fn with<T>(&self, identifier: u64, action: impl FnOnce(&mut SpanRecord) -> T) -> Option<T> {
        locked(&self.records).get_mut(&identifier).map(action)
    }

    /// One more handle refers to the span `identifier`.
    pub fn retain(&self, identifier: u64) {
        self.with(identifier, |record| {
            record.references = record.references.saturating_add(1);
        });
    }

    /// One handle less refers to the span `identifier`; at zero the span is removed and
    /// returned.
    pub fn release(&self, identifier: u64) -> Option<SpanRecord> {
        let mut records = locked(&self.records);
        let record = records.get_mut(&identifier)?;
        record.references = record.references.saturating_sub(1);
        if record.references == 0 {
            records.remove(&identifier)
        } else {
            None
        }
    }

    /// The current thread enters the span `identifier`.
    pub fn enter(&self, identifier: u64) {
        locked(&self.stacks)
            .entry(std::thread::current().id())
            .or_default()
            .push(identifier);
    }

    /// The current thread leaves the span `identifier`.
    pub fn exit(&self, identifier: u64) {
        let mut stacks = locked(&self.stacks);
        let thread = std::thread::current().id();
        if let Some(stack) = stacks.get_mut(&thread) {
            if let Some(position) = stack.iter().rposition(|entered| *entered == identifier) {
                stack.remove(position);
            }
            if stack.is_empty() {
                stacks.remove(&thread);
            }
        }
    }

    /// The span the current thread is in, if any.
    pub fn current(&self) -> Option<u64> {
        locked(&self.stacks)
            .get(&std::thread::current().id())
            .and_then(|stack| stack.last().copied())
    }
}
