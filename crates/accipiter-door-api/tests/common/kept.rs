//! The kept receipts behind the core of the test door, in memory.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_core::interfaces::{KeptReceipts, PortFuture, ReceiptOwner, StoreError};

/// The kept receipts, in memory; a test can make the store unavailable.
#[derive(Default)]
pub struct MemoryReceipts {
    pub kept: Mutex<BTreeMap<RequestId, (ReceiptOwner, SignedReceipt)>>,
    pub unavailable: AtomicBool,
}

impl KeptReceipts for MemoryReceipts {
    fn keep<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            let mut kept = self.kept.lock().unwrap();
            kept.insert(request_id, (owner.clone(), receipt.clone()));
            Ok(())
        };
        Box::pin(async move { outcome })
    }

    fn keep_again<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        self.keep(request_id, owner, receipt)
    }

    fn find<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
    ) -> PortFuture<'a, Result<Option<SignedReceipt>, StoreError>> {
        let found = self
            .kept
            .lock()
            .unwrap()
            .get(&request_id)
            .filter(|(kept_owner, _)| kept_owner == owner)
            .map(|(_, receipt)| receipt.clone());
        Box::pin(async move { Ok(found) })
    }

    fn find_any(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<SignedReceipt>, StoreError>> {
        let found = self
            .kept
            .lock()
            .unwrap()
            .get(&request_id)
            .map(|(_, receipt)| receipt.clone());
        Box::pin(async move { Ok(found) })
    }
}
