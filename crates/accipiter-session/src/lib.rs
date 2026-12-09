//! Session tickets and adoption of publications, including reading the Mergus catalog.
//!
//! [`SessionTickets`] issues and validates the session tickets of a replica, keeps the history
//! of the ticket keys and the list of closed sessions (SES-2, SES-7.1 to SES-7.3).
//!
//! In 0.3.0 a publication is adopted once, at start-up (SES-6.2): [`read_publication`] reads the
//! pointer of the environment, the manifest it names, checked against the Mergus manifest
//! contract, its catalog documents, its tables and the end of its rollback window, which the
//! executors read (EXD-4); [`Publications`] keeps the adopted publication, which the
//! request path reads (REC-5.3), and the list of adoptions (SES-6.6). Validating the active model
//! against the catalog state is Menura's, through `accipiter-semantic` (ENG-1.4, SES-6.3).

#![forbid(unsafe_code)]

mod catalog;
mod failure;
mod publications;
mod tickets;

pub use catalog::{ManifestTable, MergusEnvironment, PinKind, Publication, read_publication};
pub use failure::AdoptionFailure;
pub use publications::{Adoption, Publications};
pub use tickets::{
    IssueError, IssuedTicket, KeyRejected, SessionDescription, SessionKind, SessionTickets,
    TicketClaims, TicketKey, TicketRejection, TicketSettings,
};
