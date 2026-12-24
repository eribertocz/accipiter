//! What the record of an alarm holds (OPS-5.7).

/// An alarm that opens or closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlarmEvent {
    /// The alarm type, for example `regeneration_mismatch` (RCP-5.2).
    pub alarm_type: &'static str,
    /// Whether it opens or closes. An alarm without a closing condition never closes.
    pub change: AlarmChange,
}

/// What happens to an alarm (OPS-5.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmChange {
    /// `open`: it is counted on `accipiter_alarms_total` too.
    Opened,
    /// `closed`.
    Closed,
}
