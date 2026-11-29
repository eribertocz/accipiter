//! One door: the API door.
//!
//! In 0.1.0 the door holds only its [route table](routes::ROUTES): every method and path the API
//! offers, with the first version that offers it. The `openapi` check compares this table with
//! the hand-written description `spec/doors/api/openapi.yaml` (API-8.2, TEC-5.2).

#![forbid(unsafe_code)]

pub mod route;
pub mod routes;
