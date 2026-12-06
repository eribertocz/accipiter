//! Call Menura through its public functions.
//!
//! The one crate that depends on `menura-core` (ENG-1.4, ENG-2.5). So far it validates a model
//! against the catalog state of a publication in Menura's strict mode (SES-6.2, SES-6.3); the
//! model registry and the active-model pointer come with ADM-3.

#![forbid(unsafe_code)]

mod validation;

pub use validation::{ModelRejected, validate_model};
