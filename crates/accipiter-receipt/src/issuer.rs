//! The receipt component as the request path uses it (`ReceiptIssuer` of `accipiter-ports`): a
//! thin adapter over [`FingerprintAccumulator`], [`user_receipt`] and [`ReceiptSigner`], which
//! also publishes the document of the receipt keys (RCP-4.3).

use accipiter_contracts::documents::receipt::Dialect;
use accipiter_contracts::{NonEmptyText, SignedReceipt};
use accipiter_ports::{
    Clock, FingerprintFailure, KeySetFailure, ObjectStore, PortFuture, ReceiptFacts,
    ReceiptFailure, ReceiptIssuer, ResultColumn, ResultFingerprinter,
};
use arrow::array::RecordBatch;

use crate::arrow_rows::rows;
use crate::error::ReceiptError;
use crate::fingerprint::{Column, FingerprintAccumulator};
use crate::logical_type_document::logical_type;
use crate::signer::ReceiptSigner;
use crate::user_receipt::{
    ColumnMeaning, EngineVersion, Publication, ReceiptInputs, StartRecord, user_receipt,
};

/// The receipt component of a replica: its signer and the publication adopted at start-up,
/// whose `published_at` the receipt states (RCP-2.10), if one was adopted.
#[derive(Debug)]
pub struct ReceiptComponent<S, C> {
    signer: ReceiptSigner<S, C>,
    publication: Option<Publication>,
}

impl<S: ObjectStore, C: Clock> ReceiptComponent<S, C> {
    /// The component that signs with `signer` the receipts of results read from `publication`.
    #[must_use]
    pub const fn new(signer: ReceiptSigner<S, C>, publication: Publication) -> Self {
        Self {
            signer,
            publication: Some(publication),
        }
    }

    /// The component of a replica that adopted no publication. No data request reaches its
    /// receipts, which stop at stage 4 with `ACC_REC_NO_DATA_PUBLICATION` (REC-5.3), and any
    /// receipt asked of it fails with `ACC_INTERNAL`; it still publishes the receipt keys
    /// (RCP-4.3, API-9.2a).
    #[must_use]
    pub const fn without_publication(signer: ReceiptSigner<S, C>) -> Self {
        Self {
            signer,
            publication: None,
        }
    }

    async fn sign(&self, facts: &ReceiptFacts) -> Result<SignedReceipt, ReceiptFailure> {
        let receipt = user_receipt(self.inputs(facts)?).map_err(failure)?;
        self.signer.sign(&receipt).await.map_err(failure)
    }

    fn inputs(&self, facts: &ReceiptFacts) -> Result<ReceiptInputs, ReceiptFailure> {
        let publication = self.publication.as_ref().ok_or(ReceiptFailure::Internal)?;
        if facts.manifest_id.as_str() != publication.manifest_id.as_str() {
            return Err(ReceiptFailure::Internal);
        }
        let dialect: Dialect = serde_json::from_value(facts.dialect.clone().into())
            .map_err(|_| ReceiptFailure::Internal)?;
        Ok(ReceiptInputs {
            request_id: facts.request_id,
            computed_at: facts.computed_at,
            delivered_at: facts.delivered_at,
            cache: false,
            model: text(facts.model.as_str())?,
            publication: publication.clone(),
            tables_read: facts
                .tables_read
                .iter()
                .map(|table| text(table))
                .collect::<Result<_, _>>()?,
            reference_time: constrained(&facts.reference_time)?,
            time_zone: text(&facts.time_zone)?,
            columns: facts
                .columns
                .iter()
                .map(|meaning| {
                    Ok(ColumnMeaning {
                        name: text(&meaning.name)?,
                        label: meaning.label.clone(),
                        description: meaning.description.clone(),
                    })
                })
                .collect::<Result<_, ReceiptFailure>>()?,
            rows: u32::try_from(facts.rows).map_err(|_| ReceiptFailure::Internal)?,
            fingerprint: crate::fingerprint::ResultFingerprint::parse(&facts.fingerprint)
                .ok_or(ReceiptFailure::Internal)?,
            engine: EngineVersion {
                dialect,
                version: text(&facts.engine_version)?,
            },
            start_record: StartRecord {
                chain_id: text(&facts.start_record.chain_id)?,
                seq: facts.start_record.seq,
                hash: constrained(&facts.start_record.hash)?,
            },
        })
    }
}

impl<S: ObjectStore, C: Clock> ReceiptIssuer for ReceiptComponent<S, C> {
    fn fingerprinter(
        &self,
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

    fn issue<'a>(
        &'a self,
        facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>> {
        Box::pin(self.sign(facts))
    }

    fn key_set(&self) -> PortFuture<'_, Result<String, KeySetFailure>> {
        Box::pin(async { self.signer.key_set().await.map_err(KeySetFailure::from) })
    }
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
