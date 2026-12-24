//! The objects of the counts in the work place: `usage/<day>/<start of the replica>.json`
//! (DIS-4.4a, OPS-2.5).

use accipiter_ports::{ObjectKey, StoreError, UtcDay, WorkStore};

use super::counts::UseCounts;

/// The folder of the counts in the work place.
const FOLDER: &str = "usage";

/// The key of the counts of `day` of the replica whose start is `replica`.
fn object_key(day: UtcDay, replica: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{FOLDER}/{}/{replica}.json", day.text()))
}

/// The day of the counts at `key`, or `None` when the key is not of one.
fn day_of(key: &ObjectKey) -> Option<UtcDay> {
    let (day, replica) = key
        .as_str()
        .strip_prefix(FOLDER)?
        .strip_prefix('/')?
        .strip_suffix(".json")?
        .split_once('/')?;
    (!replica.contains('/')).then(|| UtcDay::parse(day))?
}

/// Writes the counts `counts` of `day` of the replica whose start is `replica`. An object already
/// there is one this replica wrote before without knowing that it did.
///
/// # Errors
///
/// [`StoreError`] when it cannot be written.
pub(super) async fn write<W: WorkStore>(
    work: &W,
    day: UtcDay,
    replica: &str,
    counts: &UseCounts,
) -> Result<(), StoreError> {
    let key = object_key(day, replica).ok_or(StoreError::Unavailable)?;
    let bytes = counts.document().ok_or(StoreError::Unavailable)?;
    work.create(&key, bytes).await.map(|_| ())
}

/// The sum of the counts every replica wrote from the day `first` to the one before `end`. An
/// object that is not a document of counts adds nothing.
///
/// # Errors
///
/// [`StoreError`] when one cannot be read: a partial sum would be another table.
pub(super) async fn sum<W: WorkStore>(
    work: &W,
    first: UtcDay,
    end: UtcDay,
) -> Result<UseCounts, StoreError> {
    let mut total = UseCounts::default();
    for (day, key) in listed(work).await? {
        if day < first || day >= end {
            continue;
        }
        let object = work.read(&key).await?;
        if let Some(counts) = object.and_then(|object| UseCounts::read(&object.bytes)) {
            total.add(counts);
        }
    }
    Ok(total)
}

/// Deletes the counts of the days before `first`. A failed deletion is left for the next day
/// (OPS-2.5).
pub(super) async fn delete_before<W: WorkStore>(work: &W, first: UtcDay) {
    let Ok(objects) = listed(work).await else {
        return;
    };
    for (day, key) in objects {
        if day < first {
            let _ = work.delete(&key).await;
        }
    }
}

/// The key of the counts of every replica and day, with its day.
async fn listed<W: WorkStore>(work: &W) -> Result<Vec<(UtcDay, ObjectKey)>, StoreError> {
    let folder = ObjectKey::new(FOLDER).ok_or(StoreError::Unavailable)?;
    let entries = work.list(Some(&folder)).await?;
    let days = entries.into_iter().filter_map(|entry| {
        let day = day_of(&entry.key)?;
        Some((day, entry.key))
    });
    Ok(days.collect())
}
