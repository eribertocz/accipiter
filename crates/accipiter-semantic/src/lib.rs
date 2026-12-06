//! Call Menura through its public functions; the model registry and the active-model pointer.
//!
//! The one crate that depends on `menura-core` (ENG-1.4, ENG-2.5). It validates a model against
//! the catalog state of a publication in Menura's strict mode (SES-6.2, SES-6.3), and keeps the
//! registered versions of the model and the pointer to the active one in the durable place
//! (ADM-3, OPS-2): [`DurableModelRegistry`]. It compiles the questions of the request path
//! against the pinned model and publication (REC-6): [`SemanticCompiler`].

#![forbid(unsafe_code)]

mod compiler;
mod registry;
mod validation;
mod version;

pub use compiler::SemanticCompiler;
pub use registry::{DurableModelRegistry, REREAD_INTERVAL, SecondApprover};
pub use validation::{ModelRejected, validate_model};
