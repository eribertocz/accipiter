//! Why a ticket is not accepted, and why one is not issued or a session not closed. None of
//! them carries the ticket or a part of it (SES-2.8, ENG-3.10).

use std::fmt;

use accipiter_contracts::codes::{ErrorCode, TicketCause};
use accipiter_ports::{RequestIdError, StoreError};

/// A ticket that is not accepted (SES-2.4, SES-2.6, SES-7.1, SES-7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketRejection {
    /// `ACC_SES_UNAVAILABLE`: the list of closed sessions has not been read for 60 s (SES-7.3).
    Unavailable,
    /// `ACC_SES_TICKET_INVALID`, with its exact cause for the end record (SES-2.6).
    Invalid(TicketCause),
    /// `ACC_SES_EXPIRED` (SES-7.1).
    Expired,
    /// The code of the durable place: the key of an unknown `kid` could not be read (SES-2.9).
    Storage(StoreError),
}

impl TicketRejection {
    /// The code the client receives.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Unavailable => ErrorCode::SesUnavailable,
            Self::Invalid(cause) => cause.client_code(),
            Self::Expired => ErrorCode::SesExpired,
            Self::Storage(error) => error.code(),
        }
    }

    /// The exact cause, written only to the audit log; `None` unless the ticket is invalid.
    #[must_use]
    pub const fn cause(self) -> Option<TicketCause> {
        match self {
            Self::Invalid(cause) => Some(cause),
            Self::Unavailable | Self::Expired | Self::Storage(_) => None,
        }
    }
}

impl fmt::Display for TicketRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for TicketRejection {}

/// A ticket could not be issued. The code is `ACC_INTERNAL`, except for a durable place that
/// cannot take the key history (ERR-1.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueError {
    /// The public key could not be written to the history before its first ticket (SES-2.9).
    KeyHistory(StoreError),
    /// The session identifier could not be generated.
    Identifier(RequestIdError),
    /// The description is not a session: its expiry is not after its issue.
    Description,
    /// The ticket could not be written.
    Internal,
}

impl IssueError {
    /// The code of the failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::KeyHistory(error) => error.code(),
            Self::Identifier(_) | Self::Description | Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for IssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for IssueError {}
