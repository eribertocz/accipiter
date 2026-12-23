//! Who learns of what the cache finds wrong (CCH-4.3).

use crate::PortFuture;

/// Who records what the cache finds wrong and whoever keeps the installation has to know. It
/// never learns the key of an entry nor anything of its content (CCH-9.2).
pub trait CacheMonitor: Send + Sync {
    /// An entry of the shared tier did not verify and is being removed (CCH-4.3). It is told once
    /// per reading, never awaited by a request.
    fn entry_corrupt(&self) -> PortFuture<'_, ()>;
}
