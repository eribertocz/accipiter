//! Lanes, queues, quotas and circuit breakers.
//!
//! 0.3.0 has one lane, which serves every request with the general limits (LIM-1.1): the limits
//! of an execution ([`LaneLimits`]), the requests per minute ([`RequestRate`]) and the
//! simultaneous requests ([`ConcurrentRequests`]) of each user in the lane, put together behind
//! the interface of [`accipiter_ports::RequestLimits`] by [`Limits`].
//!
//! No decision here depends on roles, attributes or scopes: limits are not access control
//! (LIM-1.4).

#![forbid(unsafe_code)]

mod component;
mod concurrency;
mod lane;
mod rate;

pub use component::Limits;
pub use concurrency::ConcurrentRequests;
pub use lane::LaneLimits;
pub use rate::{RATE_WINDOW, RequestRate};
