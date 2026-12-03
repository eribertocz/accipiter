//! The failures of the storage interface. They carry no key, no content and no message of the
//! store (ENG-3.10).

use std::fmt;

use accipiter_contracts::codes::ErrorCode;

/// A failure of an [`ObjectStore`](super::ObjectStore).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreError {
    /// `ACC_OPS_STORAGE_UNAVAILABLE`: the place cannot be reached (OPS-2).
    Unavailable,
    /// `ACC_OPS_STORAGE_FULL`: the write would pass the cap of the place (OPS-2.6).
    Full,
}

impl StoreError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Unavailable => ErrorCode::OpsStorageUnavailable,
            Self::Full => ErrorCode::OpsStorageFull,
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for StoreError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_2_6_each_failure_has_its_code_and_message() {
        assert_eq!(
            StoreError::Unavailable.code().text(),
            "ACC_OPS_STORAGE_UNAVAILABLE"
        );
        assert_eq!(StoreError::Full.code().text(), "ACC_OPS_STORAGE_FULL");
        assert_eq!(
            StoreError::Full.to_string(),
            "Storage is full. Try again later."
        );
    }
}
