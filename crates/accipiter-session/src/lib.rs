//! Session tickets and adoption of publications, including reading the Mergus catalog.
//!
//! [`SessionTickets`] issues and validates the session tickets of a replica, keeps the history
//! of the ticket keys and the list of closed sessions (SES-2, SES-7.1 to SES-7.3).
//!
//! A publication is adopted at start-up and whenever the pointer names a new one (SES-6.1,
//! SES-6.2): [`read_pointer`] reads the pointer of the environment, and [`read_manifest`] the
//! manifest it names, checked against the Mergus manifest contract, its catalog documents, its
//! tables and the end of its rollback window, which the executors read (EXD-4);
//! [`MergusVersions`] tells the cache which publications were withdrawn and which versions each
//! one introduced (SES-6.8, CCH-6.1);
//! [`Publications`] holds the publication offered, which the request path reads (REC-5.3) and
//! which is replaced atomically (SES-6.5); [`AdoptionList`] keeps the list of adopted
//! publications in the durable place and looks them up (SES-4.1, SES-6.6). Validating the active
//! model against the catalog state is Menura's, through `accipiter-semantic` (ENG-1.4, SES-6.3).
//!
//! Until a publication is adopted, no publication is offered to the request path (SES-6.2):
//!
//! ```
//! use accipiter_session::Publications;
//!
//! let publications = Publications::new();
//! assert!(publications.offered().is_none());
//! assert!(publications.manifest_id().is_none());
//! ```

#![forbid(unsafe_code)]

mod adoptions;
mod catalog;
mod failure;
mod form;
mod publications;
mod sessions;
mod tickets;

pub use adoptions::AdoptionList;
pub use catalog::{
    MergusEnvironment, MergusVersions, Publication, read_manifest, read_pointer, read_publication,
};
pub use failure::AdoptionFailure;
pub use form::session_form;
pub use publications::Publications;
pub use sessions::{SessionService, SessionServices, SessionSettings};
pub use tickets::{
    IssueError, IssuedTicket, KeyRejected, SessionDescription, SessionKind, SessionTickets,
    TicketClaims, TicketKey, TicketRejection, TicketSettings, ValidTicket,
};
