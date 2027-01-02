//! The measurements of the performance targets (ENG-7.2). Their models and requests are generated
//! by code from fixed parameters, so every run reads the same inputs. It is never shipped.
//!
//! - [`shape`]: the parameters of the generated model.
//! - [`documents`]: its model and catalog documents.
//! - [`compilation`]: the time of `compile` when each request loads the model and when the loaded
//!   model is kept.
//! - [`catalog`]: the time of the first page of the catalog, made for the request or in memory.
//! - [`results`]: what the result cache adds to a request: a hit, and a miss with its gathering.
//! - [`fingerprints`]: what the fingerprint of a result costs for each row.
//! - [`search`]: the time of a search over the catalog of the model.
//! - [`load`]: the load test of the release binary (TST-2.10a), which passes or fails.
//!
//! ```
//! use accipiter_benchmarks::documents;
//! use accipiter_benchmarks::shape::Shape;
//!
//! let shape = Shape::TARGET;
//! assert_eq!((shape.total_metrics(), shape.total_fields()), (1_000, 5_000));
//! assert_eq!(documents::model(&shape), documents::model(&shape));
//! ```

#![forbid(unsafe_code)]

pub mod catalog;
pub mod compilation;
pub mod documents;
pub mod fingerprints;
pub mod load;
pub mod results;
pub mod search;
pub mod shape;
