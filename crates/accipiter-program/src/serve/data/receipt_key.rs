//! The receipt key of a replica: read from the secrets directory at start-up, compared with the
//! keys of the other uses, and recorded in the history of the durable place (RCP-4.3, OPS-4.3a).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};

use accipiter_storage::places::Place;

use super::super::ServeFailure;
use super::super::clock::ReplicaClock;
use super::super::keys::{RECEIPT_SIGNING_KEY, ReadKeys};
use super::super::secrets::failure;
use super::DataInputs;

/// The receipt component of a replica.
pub(in crate::serve) type ReplicaReceipts = ReceiptComponent<&'static Place, ReplicaClock>;

/// The receipt component, with the receipt signing key read from the secrets directory. It states
/// the publication each request pinned, and still publishes the receipt keys without an adopted
/// publication (RCP-4.3). The instant at which the key is read is kept here, and [`record`] writes
/// it once every check of the start has passed. The keys read so far are returned with it, so that the keys read
/// later are compared with it (OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read.
pub(in crate::serve) fn receipts(
    inputs: &DataInputs<'_>,
) -> Result<(Arc<ReplicaReceipts>, ReadKeys), ServeFailure> {
    let mut keys = ReadKeys::default();
    let signing_key = inputs
        .secrets
        .signing_key(&inputs.startup.receipt_key)
        .map_err(|error| failure(&error))?;
    keys.signing(RECEIPT_SIGNING_KEY, signing_key.public_key())?;
    let key =
        ReceiptKey::from_pkcs8(signing_key.pkcs8()).map_err(|_| ServeFailure::SecretInvalid)?;
    drop(signing_key);
    let signer = ReceiptSigner::new(key, inputs.places.durable(), inputs.clock.clone());
    Ok((Arc::new(ReceiptComponent::new(signer)), keys))
}

/// Records the key of `receipts` in the durable place, with the instant at which it was read
/// (RCP-4.3). It is called after every check that can refuse the start, so that a key given to
/// this use by mistake never enters the history, which nothing rewrites (OPS-4.3a). A place that
/// cannot be written does not stop the start: `warn` gets the line of the technical log, which
/// names no key, and the first receipt records it (RCP-4.7).
pub(in crate::serve) async fn record(receipts: &ReplicaReceipts, warn: impl FnOnce(&str)) {
    if receipts.record_key().await.is_err() {
        warn(&format!(
            "{}: the receipt key could not be recorded at start-up; the first receipt records it",
            ErrorCode::RcpSigningUnavailable.text()
        ));
    }
}
