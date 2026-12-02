//! The start-up probe of conditional writes on the durable place (OPS-2.3).

use accipiter_ports::{Clock, Randomness, generate_request_id};

use super::error::StorageError;
use super::interface::{ConditionalWrite, ObjectPlace};
use super::key::ObjectKey;

/// The prefix of the probe objects: `_accipiter/probes/<UUIDv7>` (OPS-2.3).
pub const PROBE_PREFIX: &str = "_accipiter/probes";

/// Checks that `durable` honors "only if absent" (OPS-2.3): it creates the object
/// `_accipiter/probes/<UUIDv7>` twice and expects the second write to be rejected. The UUID
/// comes from `clock` and `randomness` (ENG-4.2). The object is not deleted: the durable place
/// offers no deletion.
///
/// # Errors
///
/// [`StorageError::ConditionalWriteUnsupported`] when the store does not offer the write, the
/// first write is rejected or the second one is accepted; [`StorageError::Unavailable`] or
/// [`StorageError::Full`] when the place cannot be written; [`StorageError::ProbeIdentifier`]
/// when the UUID cannot be generated.
pub async fn probe_conditional_writes<P, C, R>(
    durable: &P,
    clock: &C,
    randomness: &R,
) -> Result<(), StorageError>
where
    P: ObjectPlace + ?Sized,
    C: Clock + ?Sized,
    R: Randomness + ?Sized,
{
    let identifier =
        generate_request_id(clock, randomness).map_err(|_| StorageError::ProbeIdentifier)?;
    let key = ObjectKey::new(&format!("{PROBE_PREFIX}/{identifier}"))
        .ok_or(StorageError::ProbeIdentifier)?;
    let unsupported = StorageError::ConditionalWriteUnsupported {
        place: durable.kind(),
    };
    match durable.create(&key, Vec::new()).await? {
        ConditionalWrite::Written(_) => {}
        ConditionalWrite::Rejected => return Err(unsupported),
    }
    match durable.create(&key, Vec::new()).await? {
        ConditionalWrite::Rejected => Ok(()),
        ConditionalWrite::Written(_) => Err(unsupported),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::{Future, ready};
    use std::sync::Mutex;

    use accipiter_ports::{SeededRandomness, TestClock, UtcTimestamp};

    use super::*;
    use crate::places::cap::{Fill, MaxBytes};
    use crate::places::declaration::PlaceKind;
    use crate::places::interface::{ObjectEntry, StoredObject, Version};

    /// 2026-11-28T00:00:00Z, in nanoseconds since the Unix epoch.
    const START: i128 = 1_795_478_400_000_000_000;

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// A place that accepts every write, ignoring "only if absent" and "only if unchanged".
    #[derive(Default)]
    struct Unconditional {
        objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    }

    impl Unconditional {
        fn store(&self, key: &ObjectKey, bytes: Vec<u8>) -> Version {
            self.objects.lock().unwrap().insert(key.clone(), bytes);
            Version::new(None, None)
        }
    }

    impl ObjectPlace for Unconditional {
        fn kind(&self) -> PlaceKind {
            PlaceKind::Durable
        }

        fn fill(&self) -> Fill {
            Fill {
                used_bytes: 0,
                max_bytes: MaxBytes::new(1_000).unwrap(),
            }
        }

        fn write(
            &self,
            key: &ObjectKey,
            bytes: Vec<u8>,
        ) -> impl Future<Output = Result<Version, StorageError>> + Send {
            ready(Ok(self.store(key, bytes)))
        }

        fn create(
            &self,
            key: &ObjectKey,
            bytes: Vec<u8>,
        ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
            ready(Ok(ConditionalWrite::Written(self.store(key, bytes))))
        }

        fn update(
            &self,
            key: &ObjectKey,
            bytes: Vec<u8>,
            _expected: &Version,
        ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
            ready(Ok(ConditionalWrite::Written(self.store(key, bytes))))
        }

        fn read(
            &self,
            key: &ObjectKey,
        ) -> impl Future<Output = Result<Option<StoredObject>, StorageError>> + Send {
            let stored = self
                .objects
                .lock()
                .unwrap()
                .get(key)
                .map(|bytes| StoredObject {
                    bytes: bytes.clone(),
                    version: Version::new(None, None),
                });
            ready(Ok(stored))
        }

        fn list(
            &self,
            _prefix: Option<&ObjectKey>,
        ) -> impl Future<Output = Result<Vec<ObjectEntry>, StorageError>> + Send {
            ready(Ok(Vec::new()))
        }
    }

    #[test]
    fn ops_2_3_the_probe_refuses_a_store_that_does_not_honor_only_if_absent() {
        let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(START));
        let randomness = SeededRandomness::new(7);
        let error = block_on(probe_conditional_writes(
            &Unconditional::default(),
            &clock,
            &randomness,
        ))
        .unwrap_err();
        assert_eq!(
            error,
            StorageError::ConditionalWriteUnsupported {
                place: PlaceKind::Durable
            }
        );
        assert_eq!(error.code().text(), "ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED");
        assert_eq!(
            error.code().message(),
            "The durable store does not support conditional writes."
        );
    }
}
