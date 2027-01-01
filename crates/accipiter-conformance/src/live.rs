//! The real Accipiter that a case runs against (CFS-1.1, CFS-3.2): the program of this commit with
//! the injected clock, installed for one computer, with a Mergus catalog, test issuers and a
//! telemetry receiver of the case, all of them new for each case and door (CFS-3.10).

pub mod actions;
pub mod administration;
pub mod catalog;
pub mod configuration;
pub mod doors;
pub mod executor;
pub mod http;
pub mod identity;
pub mod installation;
pub mod issuer;
pub mod listener;
pub mod process;
pub mod steps;
pub mod time;
