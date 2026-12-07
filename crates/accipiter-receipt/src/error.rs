//! The failures of the receipt component. They carry no receipt content and no key (ENG-3.10).

use std::fmt;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{KeySetFailure, StoreError};

/// A failure of the receipt component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReceiptError {
    /// `ACC_RCP_SIGNING_UNAVAILABLE`: the signing key cannot sign now, so no result may be
    /// delivered (RCP-4.7).
    SigningUnavailable,
    /// The durable place failed while the published keys were read (RCP-4.3).
    Storage(StoreError),
    /// `ACC_INTERNAL`: a receipt or a key document could not be built or read (ERR-1.9).
    Internal,
}

impl ReceiptError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::SigningUnavailable => ErrorCode::RcpSigningUnavailable,
            Self::Storage(error) => error.code(),
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for ReceiptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for ReceiptError {}

impl From<ReceiptError> for KeySetFailure {
    /// The failure of the document of the receipt keys (RCP-4.3): the failure of the durable
    /// place keeps its own code, and any other failure is `ACC_INTERNAL`.
    fn from(error: ReceiptError) -> Self {
        match error {
            ReceiptError::Storage(error) => Self::Storage(error),
            ReceiptError::SigningUnavailable | ReceiptError::Internal => Self::Internal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_4_7_an_unavailable_key_answers_its_code_and_message() {
        let error = ReceiptError::SigningUnavailable;
        assert_eq!(error.code().text(), "ACC_RCP_SIGNING_UNAVAILABLE");
        assert_eq!(
            error.to_string(),
            "The receipt signing key is unavailable. Try again later."
        );
        assert_eq!(
            ReceiptError::Storage(StoreError::Unavailable).code(),
            ErrorCode::OpsStorageUnavailable
        );
        assert_eq!(ReceiptError::Internal.code(), ErrorCode::Internal);
    }
}
