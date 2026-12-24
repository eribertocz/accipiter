//! The two functions of the administrator over the result cache: its usage and its purge
//! (CCH-7, CCH-10). Both are recorded like every administration action (ADM-1.2): the start
//! record, confirmed by the store, comes before the mark of a purge (CCH-7.2).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    CachePartition, CacheUsage, Identity, PublicationState, PurgeFailure, PurgeRange, Purged,
    RecordedPurge, Status,
};

use super::administration::{admin_action, error_status};
use super::{AdminReceived, QueryPath, failures};

/// The answer to a purge (CCH-10.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachePurge {
    /// The purge that was made.
    pub purged: Purged,
    /// Whether the publication in use has the table that was asked, so that a misspelled name is
    /// seen; `None` when no table was asked.
    pub table_in_publication: Option<bool>,
}

/// The usage of a cache that is on (CCH-10.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheState {
    /// The partition of the engine of the replica; `None` for a replica without one.
    pub partition: Option<CachePartition>,
    /// What the cache takes, and the last purge it knows.
    pub usage: CacheUsage,
}

impl QueryPath {
    /// The usage of the cache, asked by `received` for `identity`, who holds `accipiter:admin`;
    /// `None` when the cache is off (CCH-10.1).
    ///
    /// # Errors
    ///
    /// `ACC_AUD_UNAVAILABLE` when the start record is not confirmed (AUD-1.2).
    pub async fn cache_usage(
        &self,
        received: &AdminReceived,
        identity: &Identity,
    ) -> Result<Option<CacheState>, Box<ErrorDocument>> {
        let action = admin_action(received, Some(identity));
        self.start_action(received, &action).await?;
        let usage = self.cache.as_ref().and_then(|cache| cache.usage());
        self.end_action(action, Status::Ok).await;
        Ok(usage.map(|usage| CacheState {
            partition: self.partition(),
            usage,
        }))
    }

    fn partition(&self) -> Option<CachePartition> {
        let executor = self.components.executors.first()?;
        Some(CachePartition {
            dialect: executor.dialect().to_owned(),
            engine_version: executor.engine_version().to_owned(),
        })
    }

    /// Purges `range` of the cache, asked by `received` for `identity`, who holds
    /// `accipiter:admin`: its start record first, then its mark, then its end record with the
    /// number of the mark (CCH-7.2, CCH-7.4).
    ///
    /// # Errors
    ///
    /// `ACC_AUD_UNAVAILABLE` when the start record is not confirmed, and then nothing is purged;
    /// `ACC_CCH_PURGE_INVALID` on `/manifest_id` when the Mergus catalog does not have the
    /// manifest; `ACC_CCH_PURGE_UNAVAILABLE` when the mark cannot be written (CCH-10.3).
    pub async fn purge_cache(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        range: PurgeRange,
    ) -> Result<CachePurge, Box<ErrorDocument>> {
        let mut action = admin_action(received, Some(identity));
        action.purge = Some(RecordedPurge {
            range: range.clone(),
            mark: None,
        });
        self.start_action(received, &action).await?;
        let purged = match &self.cache {
            Some(cache) => cache.purge(&range).await,
            None => Err(PurgeFailure::Unavailable),
        };
        let status = match &purged {
            Ok(_) => Status::Ok,
            Err(failure) => error_status(code(*failure)),
        };
        action.purge = Some(RecordedPurge {
            mark: purged.as_ref().ok().map(|purged| purged.mark),
            range: range.clone(),
        });
        self.end_action(action, status).await;
        let purged = purged.map_err(|failure| {
            let error = AccipiterError::new(code(failure), received.request_id);
            let error = match failure {
                PurgeFailure::ManifestUnknown => error.with_location("/manifest_id".to_owned()),
                PurgeFailure::Unavailable => error,
            };
            Box::new(failures::document(error, received.request_id))
        })?;
        Ok(CachePurge {
            purged,
            table_in_publication: self.publishes(&range),
        })
    }

    /// Whether the publication in use has the table of `range`; `None` for another range.
    fn publishes(&self, range: &PurgeRange) -> Option<bool> {
        let PurgeRange::Table(name) = range else {
            return None;
        };
        let PublicationState::Adopted(publication) = self.components.publication.current() else {
            return Some(false);
        };
        let manifest = publication.manifest();
        Some(manifest.is_some_and(|manifest| {
            let mut tables = manifest.tables.iter();
            tables.any(|table| table.name == *name)
        }))
    }
}

/// The code of `failure` (CCH-10.3).
const fn code(failure: PurgeFailure) -> ErrorCode {
    match failure {
        PurgeFailure::ManifestUnknown => ErrorCode::CchPurgeInvalid,
        PurgeFailure::Unavailable => ErrorCode::CchPurgeUnavailable,
    }
}
