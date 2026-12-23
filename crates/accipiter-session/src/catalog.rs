//! The Mergus catalog: its layout, its manifest contract and the reading of a publication
//! (SES-6.2, SES-6.6).

mod keys;
mod read;
mod schema;
mod tables;
mod versions;

pub use keys::MergusEnvironment;
pub use read::{Publication, read_manifest, read_pointer, read_publication};
pub use versions::MergusVersions;
