//! The list of time zones of `serve` (SES-3.3): read from a worker process once at start-up,
//! and, while no read has succeeded, again at each opening of a session, without waiting for a
//! publication to start the worker processes of the lane. After one success it is never read
//! again in the process. A failed read does not stop the start-up: opening then answers
//! `ACC_SES_UNAVAILABLE`, which the session component gives (SES-3.3).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_core::interfaces::PortFuture;
use accipiter_ports::{TimeZoneNames, TimeZonesUnavailable};

/// One read of the list.
pub type TimeZoneRead = dyn Fn() -> Result<BTreeSet<String>, TimeZonesUnavailable> + Send + Sync;

/// The list of time zones, read by a blocking `read` until one read succeeds.
pub struct ReadOnceTimeZones {
    read: Arc<TimeZoneRead>,
    names: Arc<Mutex<Option<BTreeSet<String>>>>,
}

impl ReadOnceTimeZones {
    /// The list read by `read`, read once now (SES-3.3). Its failure is kept for the next
    /// opening, which reads again.
    pub async fn start(read: Arc<TimeZoneRead>) -> Self {
        let list = Self {
            read,
            names: Arc::new(Mutex::new(None)),
        };
        let _ = list.names().await;
        list
    }
}

impl TimeZoneNames for ReadOnceTimeZones {
    fn names(&self) -> PortFuture<'_, Result<BTreeSet<String>, TimeZonesUnavailable>> {
        let read = Arc::clone(&self.read);
        let names = Arc::clone(&self.names);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                // Held during the read, so that concurrent openings never read twice at once.
                let mut known = names.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(names) = known.as_ref() {
                    return Ok(names.clone());
                }
                let names = read()?;
                *known = Some(names.clone());
                Ok(names)
            })
            .await
            .map_err(|_| TimeZonesUnavailable)?
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A read that fails `failures` times, then gives `America/La_Paz` and `UTC`; it counts its
    /// calls.
    fn counted(failures: usize) -> (Arc<TimeZoneRead>, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let read = move || {
            if counter.fetch_add(1, Ordering::SeqCst) < failures {
                Err(TimeZonesUnavailable)
            } else {
                Ok(BTreeSet::from([
                    "America/La_Paz".to_owned(),
                    "UTC".to_owned(),
                ]))
            }
        };
        (Arc::new(read), calls)
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    }

    #[test]
    fn ses_3_3_the_list_is_read_once_at_start_up_and_never_again() {
        runtime().block_on(async {
            let (read, calls) = counted(0);
            let list = ReadOnceTimeZones::start(read).await;
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            for _ in 0..3 {
                assert!(list.names().await.unwrap().contains("America/La_Paz"));
            }
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn ses_3_3_a_failed_read_is_retried_at_each_opening_until_it_succeeds() {
        runtime().block_on(async {
            let (read, calls) = counted(2);
            let list = ReadOnceTimeZones::start(read).await;
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert_eq!(list.names().await, Err(TimeZonesUnavailable));
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            let names = list.names().await.unwrap();
            assert!(names.contains("UTC"));
            assert!(!names.contains("utc"));
            assert_eq!(calls.load(Ordering::SeqCst), 3);
            list.names().await.unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 3);
        });
    }
}
