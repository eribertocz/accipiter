//! The attack catalog at the API door again, with plain HTTP on one computer (API-2.2a): the same
//! tests, with a door without TLS and the address `http://localhost:8443`, which `common` gives to
//! this binary and to no other.

#![cfg(test)]

#[path = "identity.rs"]
mod identity;
