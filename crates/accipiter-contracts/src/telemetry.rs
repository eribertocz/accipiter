//! The targets of the `tracing` events that the telemetry subscriber routes by target.
//!
//! Every crate that emits one of these events, and the subscriber that routes them, names the
//! target through these constants, so that the emitter and the subscriber cannot drift apart.
//! They live here because every crate that emits them, doors included, may depend on this
//! crate (ENG-2).

/// The target of every entry of the restricted technical log (ERR-1.6, OPS-5.3).
///
/// An event of this target carries the internal detail of an error, such as the original message
/// of the data store. It is written only to the restricted technical log and never exported
/// through OTLP (OPS-5.2).
pub const RESTRICTED_TARGET: &str = "accipiter::restricted";

/// The target of every metric observation (OPS-5.4).
///
/// An event of this target is an observation of a metric of the table of OPS-5.4; it is
/// exported as a metric, never as a log record (OPS-5.2).
pub const METRIC_TARGET: &str = "accipiter::metric";
