//! Session tickets (SES-2, SES-7.1 to SES-7.3): issuing them with the ticket key, validating
//! them in the order of SES-2.4, the history of the ticket keys in the durable place (SES-2.9)
//! and the list of closed sessions in the work place (SES-7.2, OPS-2.5, OPS-3.3).
//!
//! Only this crate holds the ticket key (ENG-1.4). No ticket appears whole in an error or in
//! `Debug` output: a session is named by its `session_id` (SES-2.8).

mod base64url;
mod closed;
mod form;
mod history;
mod key;
mod rejection;
mod service;
pub(crate) mod strict_json;
pub(crate) mod time;

pub use form::{SessionKind, TicketClaims};
pub(crate) use history::{HISTORY_FOLDER, is_key_record};
pub use key::{KeyRejected, TicketKey};
pub use rejection::{IssueError, TicketRejection};
pub use service::{IssuedTicket, SessionDescription, SessionTickets, TicketSettings, ValidTicket};
