//! One type per contract owned by Accipiter (CON-1.2), each following its schema under
//! `spec/contracts/schemas/`. Data types only: they read and write, and do nothing else
//! (ENG-1.3).

pub mod audit_record;
pub mod audit_seal;
pub mod capabilities;
pub mod catalog;
pub mod error;
pub mod job;
pub mod receipt;
pub mod request;
pub mod result;
pub mod session;
pub mod values;
