//! The failures of the audit component.

use std::fmt;

use accipiter_contracts::codes::ErrorCode;

/// A failure of the audit component. It carries no record content (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditError {
    /// `ACC_AUD_UNAVAILABLE`: the store did not confirm the record (AUD-1.2).
    Unavailable,
    /// `ACC_INTERNAL`: the chain identifier could not be drawn, or a record could not be
    /// written as canonical JSON (ERR-1.9).
    Internal,
}

impl AuditError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Unavailable => ErrorCode::AudUnavailable,
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for AuditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for AuditError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_1_2_an_unavailable_store_answers_the_audit_code() {
        assert_eq!(AuditError::Unavailable.code().text(), "ACC_AUD_UNAVAILABLE");
        assert_eq!(
            AuditError::Unavailable.to_string(),
            "The audit log is unavailable. Try again later."
        );
        assert_eq!(AuditError::Internal.code().text(), "ACC_INTERNAL");
    }
}
