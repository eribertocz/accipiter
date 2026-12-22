//! The codes that raise an alarm (class "Alarm" of the registry, OPS-5.7).

/// A code that raises an alarm (class "Alarm" of the registry, OPS-5.7), with its fixed message
/// (ERR-1.10). It never reaches a client: the client sees the code of what fails afterwards, such
/// as [`ErrorCode::AudUnavailable`](super::ErrorCode::AudUnavailable) once sealing is too late
/// (AUD-7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AlarmCode {
    /// `ACC_AUD_INTEGRITY_BROKEN`: also the `code` of a broken verification (AUD-8.3a).
    AudIntegrityBroken,
    /// `ACC_AUD_SEAL_DELAYED`: Sealing of the audit log is delayed.
    AudSealDelayed,
}

impl AlarmCode {
    /// Every code, in the order of the registry.
    pub const ALL: &'static [Self] = &[Self::AudIntegrityBroken, Self::AudSealDelayed];

    /// The text of the code, as the registry writes it.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::AudIntegrityBroken => "ACC_AUD_INTEGRITY_BROKEN",
            Self::AudSealDelayed => "ACC_AUD_SEAL_DELAYED",
        }
    }

    /// The fixed English message of the code (ERR-1.5, ERR-1.10).
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::AudIntegrityBroken => "The audit log failed its integrity check.",
            Self::AudSealDelayed => "Sealing of the audit log is delayed.",
        }
    }

    /// The type of the alarm it raises, from the closed list of ADM-6.3, as the label `type`
    /// of `accipiter_alarms_total` carries it (OPS-5.7).
    #[must_use]
    pub const fn alarm_type(self) -> &'static str {
        match self {
            Self::AudIntegrityBroken => "audit_integrity_broken",
            Self::AudSealDelayed => "audit_seal_delayed",
        }
    }
}
