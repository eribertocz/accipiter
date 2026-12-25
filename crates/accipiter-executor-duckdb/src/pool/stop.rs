//! The end of the worker processes when the program stops (ADM-10.3).

use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use super::{WorkerPool, stop_all};
use crate::process::WorkerProcess;

impl WorkerPool {
    /// Stops the worker processes (ADM-10.3): the free ones end now, a query still running is
    /// cancelled and its process ends, and none starts any more. It returns once none is left.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        loop {
            let mut slots = self
                .freed
                .wait_while(self.lock(), |slots| {
                    slots.iter().any(|slot| slot.busy)
                        && slots.iter().all(|slot| slot.process.is_none())
                })
                .unwrap_or_else(PoisonError::into_inner);
            let free: Vec<WorkerProcess> = slots
                .iter_mut()
                .filter_map(|slot| slot.process.take())
                .collect();
            drop(slots);
            // The wait ended with no free process, so no slot is busy either.
            if free.is_empty() {
                self.count_alive(&mut self.lock());
                return;
            }
            free.into_iter().for_each(WorkerProcess::stop);
        }
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        let slots = std::mem::take(&mut *self.lock());
        stop_all(slots);
    }
}
