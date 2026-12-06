//! The future an asynchronous interface returns, so that the core can hold the component
//! behind a pointer (ENG-2.2).

use std::future::Future;
use std::pin::Pin;

/// A boxed future of an interface, sendable between threads.
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
