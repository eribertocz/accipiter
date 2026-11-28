//! The test services a run needs (CFS-6.1).
//!
//! `just conformance` starts the identity providers, the object storage and `ClickHouse` in
//! containers of pinned versions, runs the cases and stops them. No case of 0.1.0 needs a
//! service, so [`Services::start`] starts nothing yet. Version 0.2.0 starts its services here, and
//! [`Services::stop`] stops them.

use crate::case::Case;

/// The services started for one run, stopped by [`Services::stop`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Services {
    started: Vec<String>,
}

impl Services {
    /// Start the services the due cases need. In 0.1.0 no case needs one.
    #[must_use]
    pub fn start(_cases: &[&Case]) -> Self {
        Self::default()
    }

    /// The services started, by name.
    #[must_use]
    pub fn started(&self) -> &[String] {
        &self.started
    }

    /// Stop every service started.
    pub fn stop(self) {
        drop(self.started);
    }
}
