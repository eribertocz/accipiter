//! The public keys of the issuers, as JWK sets (RFC 7517), and where they come from.
//!
//! The validator obtains the keys from a [`KeySource`]: fixed keys given by the caller, or the
//! keys fetched from the issuers and kept in memory (IDN-2.4, IDN-4).

pub(crate) mod discovery;
mod fetched_source;
mod freshness;
mod issuer_cache;
mod jwk;
mod key_set;
mod source;

pub use fetched_source::FetchedKeySource;

pub(crate) use jwk::{KeyMaterial, PublicJwk};
pub use key_set::{KeySet, KeySetError};
pub use source::{KeySource, KeysUnavailable, StaticKeySource};
