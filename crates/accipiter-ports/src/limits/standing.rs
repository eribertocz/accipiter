//! What a user reads of their own limits: those in force for them and what they consume of each
//! (LIM-11.1, LIM-11.3).

use std::num::NonZeroU64;

/// The limits of one user in one lane, on one replica (LIM-4.4 to LIM-4.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserLimits {
    /// The requests per minute: the share of the replica (LIM-4.5).
    pub requests_per_minute: NonZeroU64,
    /// The simultaneous requests: the share of the replica (LIM-4.5).
    pub concurrent_requests: NonZeroU64,
    /// The seconds of execution per day, in every replica together; `None` without a quota
    /// (LIM-4.4).
    pub daily_quota_seconds: Option<NonZeroU64>,
}

/// What one user consumes in one lane, without the request that asks (LIM-11.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consumption {
    /// The requests of the last minute, on this replica.
    pub requests_last_minute: u64,
    /// The requests queued, executing or being delivered, on this replica.
    pub concurrent_requests: u64,
    /// The seconds of execution of today, rounded down; `None` without a quota.
    pub quota_seconds_used: Option<u64>,
}

/// The limits of one user and what they consume of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserStanding {
    /// The limits in force.
    pub limits: UserLimits,
    /// The consumption.
    pub consumption: Consumption,
}
