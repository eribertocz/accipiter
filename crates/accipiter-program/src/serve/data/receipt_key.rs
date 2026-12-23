//! The receipt key of a replica: read from the secrets directory at start-up, compared with the
//! keys of the other uses, and recorded in the history of the durable place (RCP-4.3, OPS-4.3a).

use std::sync::Arc;

use accipiter_core::interfaces::ReceiptIssuer;
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};

use super::super::ServeFailure;
use super::super::keys::{RECEIPT_SIGNING_KEY, ReadKeys};
use super::super::secrets::failure;
use super::DataInputs;

/// The receipt component, with the receipt signing key read from the secrets directory. It states
/// the publication each request pinned, and still publishes the receipt keys without an adopted
/// publication (RCP-4.3). The key is recorded in the durable place here, before the door listens; a
/// place that cannot be written does not stop the start, and the first receipt records the key
/// (RCP-4.3, RCP-4.7). The keys read so far are returned with it, so that the keys read
/// later are compared with it (OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read.
pub(in crate::serve) async fn receipts(
    inputs: &DataInputs<'_>,
) -> Result<(Arc<dyn ReceiptIssuer>, ReadKeys), ServeFailure> {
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
    let _ = signer.record_key().await;
    Ok((Arc::new(ReceiptComponent::new(signer)), keys))
}
