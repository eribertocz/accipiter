//! The storage places (OPS-2): durable, seals, work and the local temporary disk.
//!
//! Each place is declared separately ([`PlaceDeclaration`], OPS-2.1) and opened into a [`Place`],
//! an [`ObjectPlace`] that writes, conditionally writes, reads and lists objects under its root
//! only (OPS-2.3, OPS-2.7). An `s3://` place is reached through the one [`S3Endpoint`] of the configuration;
//! a local place is a directory. Opening the places checks that the seals place shares no bucket
//! and no credentials with any other ([`Places::open`], OPS-2.1). Each place keeps its own size
//! cap ([`Fill`], OPS-2.6). [`open_place`] opens one place alone, for the read-only checks of
//! `accipiter check --connect` (ADM-2.4a). [`probe_conditional_writes`] checks at start-up that
//! the durable place honors "only if absent" (OPS-2.3).
//!
//! The durable, seals and work places may each be a local directory, `file:///<absolute path>`
//! (OPS-2.8). A local place serves one replica ([`check_single_replica`]) and is locked while it
//! is open (OPS-2.9); its writes are flushed to the disk before they are confirmed (OPS-2.10).
//! [`AuditProtection`] states what the seals place protects against (OPS-2.13). Each file a
//! local seals place writes is protected by the operating system, and what it obtained is kept
//! ([`SealProtection`], OPS-2.11). `[storage.seals_copy]` opens a fifth place, the copy of the
//! seals, which shares nothing with the others (OPS-2.12).
//!
//! Only the work place deletes: it is a [`WorkPlace`], a type of its own (OPS-2.2, OPS-2.5). The
//! one exception is the expiry of the audit log, which deletes in the durable place through an
//! [`ExpiryPlace`] opened with the credential of `[storage.durable_expiry]` (AUD-9.9); the durable
//! [`Place`] itself offers no deletion.
//!
//! No failure carries a credential, an object content or a message of the store (ENG-3.10).

mod cap;
mod content_tag;
mod copy;
mod declaration;
mod error;
mod expiry;
mod interface;
mod local;
mod open;
mod place;
mod probe;
mod protection;
mod replicas;
mod separation;
mod shared;
mod store;
mod walk;
mod work;

pub use accipiter_ports::{ConditionalWrite, ObjectEntry, ObjectKey, StoredObject, Version};
pub use cap::{Fill, MaxBytes};
pub use copy::open_place_copy;
pub use declaration::{
    BucketName, DeclarationFault, LocalDeclaration, PlaceDeclaration, PlaceKind, PlaceLocation,
    S3Endpoint, StorageDeclaration, Transport, local_path_from_url,
};
pub use error::{Shared, StorageCode, StorageError};
pub use expiry::ExpiryPlace;
pub use interface::ObjectPlace;
pub(crate) use local::{list_of_directory, read_from_directory};
pub use open::{Places, open_place};
pub use place::Place;
pub use probe::{PROBE_PREFIX, probe_conditional_writes};
pub use protection::SealProtection;
pub use replicas::{AuditProtection, ExpectedReplicas, check_single_replica};
pub use work::WorkPlace;
