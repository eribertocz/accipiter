//! Call Menura through its public functions; the model registry and the active-model pointer.
//!
//! The one crate that depends on `menura-core` (ENG-1.4, ENG-2.5). It validates a model against
//! the catalog state of a publication in Menura's strict mode (SES-6.2, SES-6.3), and keeps the
//! registered versions of the model and the pointer to the active one in the durable place
//! (ADM-3, OPS-2): [`DurableModelRegistry`]. It compiles the questions of the request path
//! against the pinned model and publication (REC-6), and explains them (DIS-8.1a):
//! [`SemanticCompiler`]. It describes what one identity may ask of a model (DIS-1.1):
//! [`SemanticDescriber`], which also reads the relations that back each dataset (DIS-6.5). They
//! share the models already loaded: [`LoadedModels`]. It marks the fields and metrics of the model
//! that read personal data, from Menura's `dependencies` and the personal columns of the manifest,
//! for the masking of the audit log (AUD-4.5 to AUD-4.10): [`PersonalDataMarks`], kept up to date
//! by [`MarkTable`].
//!
//! A model that Menura cannot load is not registered, and its diagnostics say why (ADM-3.1):
//!
//! ```
//! use accipiter_ports::CatalogDocuments;
//! use accipiter_semantic::{ModelRejected, validate_model};
//!
//! let catalog = CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec());
//! let rejected = validate_model(b"model: [", &catalog);
//! assert!(matches!(rejected, Err(ModelRejected::NotLoaded(_))));
//! ```

#![forbid(unsafe_code)]

mod compiler;
mod description;
mod inputs;
mod loaded;
mod marks;
mod registry;
mod shared;
mod sources;
mod validation;
mod version;

pub use compiler::{SemanticCompiler, menura_version};
pub use description::SemanticDescriber;
pub use loaded::{LoadedModels, MAX_LOADED_MODELS};
pub use marks::{MarkTable, PersonalDataMarks};
pub use registry::{DurableModelRegistry, REREAD_INTERVAL, SecondApprover, model_form};
pub use validation::{ModelRejected, validate_model};
