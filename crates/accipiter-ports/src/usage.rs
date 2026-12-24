//! The interface of the count of what the queries ask for, by which a search orders equal matches
//! (DIS-4.4, DIS-4.4a).

/// Counts the use of the metrics and fields: names only, never who asked (DIS-4.4).
///
/// The core calls it once for each request with `purpose = "query"` that ended `ok`, after its
/// end record is confirmed. A call only counts in memory: it waits for nothing and cannot fail.
pub trait UsageCounter: Send + Sync {
    /// Counts one request that asked for `metrics` and `dimensions`, as its record names them in
    /// `asked.metrics` and `asked.dimensions`. A name it asks for twice counts once.
    fn count(&self, metrics: &[String], dimensions: &[String]);
}
