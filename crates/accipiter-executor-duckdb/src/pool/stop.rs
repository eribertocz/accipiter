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
        let mut slots = self.lock();
        loop {
            let free: Vec<WorkerProcess> = slots
                .iter_mut()
                .filter_map(|slot| slot.process.take())
                .collect();
            if free.is_empty() && !slots.iter().any(|slot| slot.busy) {
                return;
            }
            if free.is_empty() {
                slots = self
                    .freed
                    .wait(slots)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            drop(slots);
            free.into_iter().for_each(WorkerProcess::stop);
            slots = self.lock();
        }
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        let slots = std::mem::take(&mut *self.lock());
        stop_all(slots);
    }
}
