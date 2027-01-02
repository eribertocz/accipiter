//! What the API door and the MCP door do alike with a function, whatever its protocol (ENG-1.6):
//! reading and checking its input, and writing its document and the values of a result.
//!
//! It knows no HTTP: a door hands over the body, the ticket that came outside it and the
//! parameters as it read them, and sends what the functions here write.
//!
//! The input of the verification of a receipt, for example, is exactly one object (RCP-6.2a):
//!
//! ```
//! use accipiter_functions::receipts::read_receipt;
//!
//! assert_eq!(read_receipt(br#"{"receipt": "a.b.c"}"#).as_deref(), Some("a.b.c"));
//! assert_eq!(read_receipt(br#"{"receipt": "a.b.c", "other": 1}"#), None);
//! ```

#![forbid(unsafe_code)]

mod body;
mod calendar;
pub mod catalog;
pub mod freshness;
mod json_result;
mod json_values;
pub mod query;
pub mod receipts;
mod rejection;
pub mod sessions;
pub mod stored;
mod ticket;
pub mod values;

pub use body::RequestBody;
pub use json_result::{batch_rows, columns_value, result_document, result_value};
pub use json_values::ValueError;
pub use rejection::{error_document, rejection_document};
pub use ticket::{OutsideTicket, read_ticket};
