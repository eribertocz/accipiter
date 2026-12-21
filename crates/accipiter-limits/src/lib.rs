//! Lanes, queues, quotas and circuit breakers.
//!
//! 0.3.0 has one lane, which serves every request with the general limits (LIM-1.1): the limits
//! of an execution ([`LaneLimits`]), the requests per minute ([`RequestRate`]) and the
//! simultaneous requests ([`ConcurrentRequests`]) of each user in the lane, put together behind
//! the interface of [`accipiter_ports::RequestLimits`] by [`Limits`].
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
//! let rate = RequestRate::new(NonZeroU64::new(1).unwrap());
//! let user = LimitedUser::new(
//!     IssuerId::new("company".to_owned()).unwrap(),
//!     Subject::new("analyst-1".to_owned()).unwrap(),
//!     Lane::new("internal".to_owned()),
//! );
//! let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(0));
//! assert!(rate.admit(&user, clock.now_monotonic()).is_ok());
//! assert!(rate.admit(&user, clock.now_monotonic()).is_err());
//! ```

#![forbid(unsafe_code)]

mod component;
mod concurrency;
mod lane;
mod rate;

pub use component::Limits;
pub use concurrency::ConcurrentRequests;
pub use lane::LaneLimits;
pub use rate::{RATE_WINDOW, RequestRate};
