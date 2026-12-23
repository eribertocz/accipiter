//! The measurements of the performance targets (ENG-7.2). Their models and requests are generated
//! by code from fixed parameters, so every run reads the same inputs. It is never shipped.
//!
//! - [`shape`]: the parameters of the generated model.
//! - [`documents`]: its model and catalog documents.
//! - [`compilation`]: the time of `compile` when each request loads the model and when the loaded
//!   model is kept.

#![forbid(unsafe_code)]

pub mod compilation;
pub mod documents;
pub mod shape;
