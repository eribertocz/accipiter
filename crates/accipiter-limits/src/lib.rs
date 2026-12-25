//! Lanes, queues, quotas and circuit breakers.
//!
//! Each lane has its limits ([`LaneLimits`]): the requests per minute ([`RequestRate`]) and the
//! simultaneous requests ([`ConcurrentRequests`]) of each user, checked at stage 3 with the daily
//! quota ([`DailyQuota`]) that the replicas share (LIM-3.1, LIM-4.4a), and the limits of an
//! execution. At stage 7 a query asks for its turn in the worker processes of
//! its lane (LIM-3.2): at once, or after a wait in the queue of the lane, where turns alternate
//! among users (LIM-5.3) and a source at its maximum, or whose circuit breaker is open, holds back
//! only the queries that read it (LIM-9). [`Limits`] puts them together behind the interface of
//! [`accipiter_ports::RequestLimits`].
//!
//! No decision here depends on roles, attributes or scopes: limits are not access control
//! (LIM-1.4).
//!
//! A user of a lane is admitted while the window holds fewer requests than the maximum (LIM-4.2):
//!
//! ```
//! use std::num::NonZeroU64;
//!
//! use accipiter_limits::RequestRate;
//! use accipiter_ports::{Clock, IssuerId, Lane, LimitedUser, Subject, TestClock, UtcTimestamp};
//!
//! let rate = RequestRate::default();
//! let maximum = NonZeroU64::new(1).unwrap();
//! let user = LimitedUser::new(
//!     IssuerId::new("company".to_owned()).unwrap(),
//!     Subject::new("analyst-1".to_owned()).unwrap(),
//!     Lane::new("internal".to_owned()),
//! );
//! let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(0));
//! assert!(rate.admit(&user, maximum, clock.now_monotonic()).is_ok());
//! assert!(rate.admit(&user, maximum, clock.now_monotonic()).is_err());
//! ```

#![forbid(unsafe_code)]

mod component;
mod concurrency;
mod lane;
mod metered;
mod overrides;
mod queue;
mod quota;
mod rate;
mod settings;
#[cfg(test)]
mod testing;

pub use component::{Limits, share};
pub use concurrency::ConcurrentRequests;
pub use lane::LaneLimits;
pub use quota::{DailyQuota, QuotaSharing, TechnicalLog};
pub use rate::{RATE_WINDOW, RequestRate};
pub use settings::{CircuitSettings, LaneSettings, LimitOverride, LimitsSettings, declared_memory};
