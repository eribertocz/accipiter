//! The receipt component as the request path uses it (`ReceiptIssuer` of `accipiter-ports`): a
//! thin adapter over [`FingerprintAccumulator`], [`user_receipt`] and [`ReceiptSigner`], which
//! also publishes the document of the receipt keys (RCP-4.3), verifies receipts against it
//! (RCP-6.2a) and reads the payload of a kept receipt (RCP-6.4a).

use accipiter_contracts::documents::receipt::Dialect;
use accipiter_contracts::{NonEmptyText, SignedReceipt, SignedSessionSummary};
use accipiter_ports::{
    Clock, FingerprintFailure, KeySetFailure, ObjectStore, PortFuture, PublishedTable,
    ReceiptCheck, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ResultColumn, ResultFingerprinter,
    SessionSummaryFacts, VerifyFailure,
};
use arrow::array::RecordBatch;
use serde_json::{Map, Value};

use crate::arrow_rows::rows;
use crate::error::ReceiptError;
use crate::fingerprint::{Column, FingerprintAccumulator, ResultFingerprint};
use crate::logical_type_document::logical_type;
use crate::session_summary::summary_payload;
use crate::signer::ReceiptSigner;
use crate::user_receipt::{
    ColumnMeaning, EngineVersion, Publication, ReceiptInputs, ReceiptSession, StartRecord,
    TableRead, user_receipt,
};
use crate::verification::CompactReceipt;

/// The receipt component of a replica: its signer. The publication a receipt states is the one
/// its request pinned, which the facts carry (REC-5.4).
#[derive(Debug)]
pub struct ReceiptComponent<S, C> {
    signer: ReceiptSigner<S, C>,
}

impl<S: ObjectStore, C: Clock> ReceiptComponent<S, C> {
    /// The component that signs receipts with `signer`.
    #[must_use]
    pub const fn new(signer: ReceiptSigner<S, C>) -> Self {
        Self { signer }
    }

    /// Records the signing key in the history, as [`ReceiptSigner::record_key`] does (RCP-4.3).
    ///
    /// # Errors
    ///
    /// [`ReceiptError::SigningUnavailable`] when the durable place cannot be written.
    pub async fn record_key(&self) -> Result<(), ReceiptError> {
        self.signer.record_key().await
    }

    async fn sign(&self, facts: &ReceiptFacts) -> Result<SignedReceipt, ReceiptFailure> {
        let receipt = user_receipt(inputs(facts)?).map_err(failure)?;
        self.signer.sign(&receipt).await.map_err(failure)
    }

    async fn sign_summary(
        &self,
        facts: &SessionSummaryFacts,
    ) -> Result<SignedSessionSummary, ReceiptFailure> {
        let payload = summary_payload(facts, self.signer.now()).map_err(failure)?;
        self.signer.sign_summary(&payload).await.map_err(failure)
    }
}

/// What the user-level receipt of `facts` is built from.
fn inputs(facts: &ReceiptFacts) -> Result<ReceiptInputs, ReceiptFailure> {
    let dialect: Dialect = serde_json::from_value(facts.dialect.clone().into())
        .map_err(|_| ReceiptFailure::Internal)?;
    Ok(ReceiptInputs {
        request_id: facts.request_id,
        session: facts.session_id.clone().map(|session_id| ReceiptSession {
            session_id,
            past: facts.past_session,
        }),
        computed_at: facts.computed_at,
        delivered_at: facts.delivered_at,
        cache: facts.cache,
        model: text(facts.model.as_str())?,
        publication: Publication {
            manifest_id: text(facts.manifest_id.as_str())?,
            published_at: facts.published_at.clone(),
            readable_until: facts.readable_until,
        },
        tables_read: facts
            .tables_read
            .iter()
            .map(table_read)
            .collect::<Result<_, _>>()?,
        reference_time: constrained(&facts.reference_time)?,
        time_zone: text(&facts.time_zone)?,
        columns: column_meanings(facts)?,
        rows: u32::try_from(facts.rows).map_err(|_| ReceiptFailure::Internal)?,
        fingerprint: fingerprint(&facts.fingerprint)?,
        page_fingerprint: facts
            .page_fingerprint
            .as_deref()
            .map(fingerprint)
            .transpose()?,
        engine: EngineVersion {
            dialect,
            version: text(&facts.engine_version)?,
        },
        start_record: StartRecord {
            chain_id: text(&facts.start_record.chain_id)?,
            seq: facts.start_record.seq,
            hash: constrained(&facts.start_record.hash)?,
        },
        retention_ends_at: facts.retention_ends_at,
    })
}

/// What each column of the result of `facts` means.
fn column_meanings(facts: &ReceiptFacts) -> Result<Vec<ColumnMeaning>, ReceiptFailure> {
    facts
        .columns
        .iter()
        .map(|meaning| {
            Ok(ColumnMeaning {
                name: text(&meaning.name)?,
                label: meaning.label.clone(),
                description: meaning.description.clone(),
            })
        })
        .collect()
}

/// The fingerprint that `text` writes.
fn fingerprint(text: &str) -> Result<ResultFingerprint, ReceiptFailure> {
    ResultFingerprint::parse(text).ok_or(ReceiptFailure::Internal)
}

/// A table read, as the manifest states it, by its logical name (RCP-2.3).
fn table_read(table: &PublishedTable) -> Result<TableRead, ReceiptFailure> {
    Ok(TableRead {
        table: text(&table.name)?,
        version: table.pin.version.clone(),
        data_as_of: table.data_as_of.clone(),
        fresh: table.fresh.clone(),
        health: table.health,
    })
}

impl<S: ObjectStore, C: Clock> ReceiptIssuer for ReceiptComponent<S, C> {
    fn fingerprinter(
        &self,
        columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure> {
        batch_fingerprinter(columns)
    }

    fn issue<'a>(
        &'a self,
        facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>> {
        Box::pin(self.sign(facts))
    }

    fn summarize<'a>(
        &'a self,
        facts: &'a SessionSummaryFacts,
    ) -> PortFuture<'a, Result<SignedSessionSummary, ReceiptFailure>> {
        Box::pin(self.sign_summary(facts))
    }

    fn key_set(&self) -> PortFuture<'_, Result<String, KeySetFailure>> {
        Box::pin(async { self.signer.key_set().await.map_err(KeySetFailure::from) })
    }

    fn verify<'a>(
        &'a self,
        receipt: &'a str,
    ) -> PortFuture<'a, Result<ReceiptCheck, VerifyFailure>> {
        Box::pin(self.signer.verify(receipt))
    }

    fn payload(&self, receipt: &SignedReceipt) -> Option<Map<String, Value>> {
        CompactReceipt::parse(receipt.as_str())?.payload()
    }
}

/// The fingerprint, over Arrow batches, of a result whose plan has `columns` (RCP-3, REC-11.4).
///
/// # Errors
///
/// [`FingerprintFailure::ResultSchemaMismatch`] when a column has a logical type no result has;
/// [`FingerprintFailure::Internal`] when a name or the column list is too long to encode.
pub fn batch_fingerprinter(
    columns: &[ResultColumn],
) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure> {
    let columns = columns
        .iter()
        .map(|column| {
            Ok(Column {
                name: column.name.clone(),
                logical_type: logical_type(&column.logical_type)
                    .ok_or(FingerprintFailure::ResultSchemaMismatch)?,
                nullable: column.nullable,
            })
        })
        .collect::<Result<Vec<_>, FingerprintFailure>>()?;
    let accumulator =
        FingerprintAccumulator::new(&columns).map_err(|_| FingerprintFailure::Internal)?;
    Ok(Box::new(ArrowFingerprinter {
        columns,
        accumulator,
    }))
}

/// The fingerprint of a result whose batches are Arrow batches (RCP-3, REC-11.4).
struct ArrowFingerprinter {
    columns: Vec<Column>,
    accumulator: FingerprintAccumulator,
}

impl ResultFingerprinter for ArrowFingerprinter {
    fn add(&mut self, batch: &RecordBatch) -> Result<(), FingerprintFailure> {
        let rows =
            rows(batch, &self.columns).map_err(|_| FingerprintFailure::ResultSchemaMismatch)?;
        for row in rows {
            self.accumulator
                .add_row(&row)
                .map_err(|_| FingerprintFailure::Internal)?;
        }
        Ok(())
    }

    fn finish(&self) -> String {
        self.accumulator.finish().as_str().to_owned()
    }
}

fn failure(error: ReceiptError) -> ReceiptFailure {
    match error {
        ReceiptError::SigningUnavailable => ReceiptFailure::SigningUnavailable,
        ReceiptError::Storage(_) | ReceiptError::Internal => ReceiptFailure::Internal,
    }
}

fn text(value: &str) -> Result<NonEmptyText, ReceiptFailure> {
    constrained(value)
}

fn constrained<T: TryFrom<String>>(value: &str) -> Result<T, ReceiptFailure> {
    T::try_from(value.to_owned()).map_err(|_| ReceiptFailure::Internal)
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::documents::receipt::{Confidence, Notice};
    use accipiter_ports::{PinKind, TablePin, TableVersion};

    use super::*;
    use crate::user_receipt::trust::{confidence, notices};

    #[test]
    fn rcp_2_3_a_pinned_table_without_a_data_token_is_stated_as_a_live_table() {
        let problem = PublishedTable {
            name: "orders".to_owned(),
            pin: TablePin {
                kind: PinKind::DucklakeSnapshot,
                snapshot_id: Some("5".to_owned()),
                version: TableVersion::from_manifest(false, None),
            },
            ..PublishedTable::live(
                "gold.main.orders".to_owned(),
                "ducklake".to_owned(),
                "ducklake:/lake/gold.ducklake".to_owned(),
            )
        };
        assert!(problem.is_live_table());
        let read = [table_read(&problem).unwrap()];
        assert_eq!(read[0].version, TableVersion::Live);
        let delivered = accipiter_ports::UtcTimestamp::from_unix_nanoseconds(0);
        let warnings = notices(&read, false, delivered);
        assert_eq!(warnings, [Notice::LiveTables]);
        assert_eq!(confidence(&read, &warnings), Confidence::NotReproducible);
    }
}
