//! The settings of `[executors.duckdb]` that this crate reads: where the engine runs and when a
//! worker process is replaced (EXD-1.6, EXD-1.7).

use std::num::NonZeroU64;
use std::time::Duration;

/// Where the engine runs: `executors.duckdb.mode` (EXD-1.1, EXD-1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorMode {
    /// `workers`: in worker processes separate from the main process (EXD-1.1).
    Workers,
    /// `in_process`: inside the main process (EXD-1.6).
    InProcess,
}

impl ExecutorMode {
    /// The mode whose configuration text is `text`, or `None` for any other text.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        match text {
            "workers" => Some(Self::Workers),
            "in_process" => Some(Self::InProcess),
            _ => None,
        }
    }
}

/// Whether the deployment runs in production: the `environment` of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deployment {
    /// `environment = "production"`, or no `environment`.
    Production,
    /// Any other `environment`.
    NotProduction,
}

/// `in_process` was asked for in production without `allow_in_process_in_production = true`
/// (EXD-1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InProcessNotAllowed;

/// The checked settings of `[executors.duckdb]` that this crate reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutorSettings {
    mode: ExecutorMode,
    recycling: Recycling,
}

impl ExecutorSettings {
    /// The settings, once `mode` is checked against `deployment` (EXD-1.6): `in_process` is
    /// allowed outside production, and in production only with
    /// `allow_in_process_in_production`.
    ///
    /// # Errors
    ///
    /// [`InProcessNotAllowed`] for `in_process` in production without the permission.
    pub fn new(
        mode: ExecutorMode,
        deployment: Deployment,
        allow_in_process_in_production: bool,
        recycling: Recycling,
    ) -> Result<Self, InProcessNotAllowed> {
        let allowed = mode == ExecutorMode::Workers
            || deployment == Deployment::NotProduction
            || allow_in_process_in_production;
        if allowed {
            Ok(Self { mode, recycling })
        } else {
            Err(InProcessNotAllowed)
        }
    }

    /// Where the engine runs.
    #[must_use]
    pub const fn mode(&self) -> ExecutorMode {
        self.mode
    }

    /// When a worker process is replaced.
    #[must_use]
    pub const fn recycling(&self) -> Recycling {
        self.recycling
    }
}

/// When a worker process is replaced by a new one, once it is free (EXD-1.7):
/// `worker_max_queries` and `worker_max_lifetime_seconds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recycling {
    max_queries: NonZeroU64,
    max_lifetime: Duration,
}

impl Recycling {
    /// A process is replaced after `max_queries` queries or once it has lived `max_lifetime`.
    #[must_use]
    pub const fn new(max_queries: NonZeroU64, max_lifetime: Duration) -> Self {
        Self {
            max_queries,
            max_lifetime,
        }
    }

    /// Whether a process that ran `queries` queries and has lived `lifetime` is replaced.
    #[must_use]
    pub fn is_due(&self, queries: u64, lifetime: Duration) -> bool {
        queries >= self.max_queries.get() || lifetime >= self.max_lifetime
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recycling() -> Recycling {
        Recycling::new(NonZeroU64::MIN, Duration::from_secs(1))
    }

    #[test]
    fn exd_1_6_in_process_is_allowed_outside_production() {
        let settings = ExecutorSettings::new(
            ExecutorMode::InProcess,
            Deployment::NotProduction,
            false,
            recycling(),
        );
        assert_eq!(
            settings.map(|settings| settings.mode()),
            Ok(ExecutorMode::InProcess)
        );
    }

    #[test]
    fn exd_1_6_in_process_in_production_needs_the_permission() {
        assert_eq!(
            ExecutorSettings::new(
                ExecutorMode::InProcess,
                Deployment::Production,
                false,
                recycling()
            ),
            Err(InProcessNotAllowed)
        );
        let allowed = ExecutorSettings::new(
            ExecutorMode::InProcess,
            Deployment::Production,
            true,
            recycling(),
        );
        assert_eq!(
            allowed.map(|settings| settings.mode()),
            Ok(ExecutorMode::InProcess)
        );
    }

    #[test]
    fn exd_1_1_workers_are_allowed_everywhere() {
        for deployment in [Deployment::Production, Deployment::NotProduction] {
            let settings =
                ExecutorSettings::new(ExecutorMode::Workers, deployment, false, recycling());
            assert_eq!(
                settings.map(|settings| settings.mode()),
                Ok(ExecutorMode::Workers)
            );
        }
    }

    #[test]
    fn exd_1_6_the_mode_texts() {
        assert_eq!(
            ExecutorMode::from_text("workers"),
            Some(ExecutorMode::Workers)
        );
        assert_eq!(
            ExecutorMode::from_text("in_process"),
            Some(ExecutorMode::InProcess)
        );
        assert_eq!(ExecutorMode::from_text("threads"), None);
    }

    #[test]
    fn exd_1_7_a_process_is_due_after_its_queries_or_its_lifetime() {
        let recycling = Recycling::new(NonZeroU64::new(3).unwrap(), Duration::from_secs(60));
        assert!(!recycling.is_due(2, Duration::from_secs(59)));
        assert!(recycling.is_due(3, Duration::ZERO));
        assert!(recycling.is_due(0, Duration::from_secs(60)));
    }
}
