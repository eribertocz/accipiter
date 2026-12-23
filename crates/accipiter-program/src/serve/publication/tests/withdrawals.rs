//! What the adoption does with the withdrawn publications: SES-6.8 and CCH-6.4.

use accipiter_ports::{AuditEvent, ManifestId, Withdrawal};

use super::Replica;
use super::doubles::MemoryCatalog;

#[test]
fn ses_6_8_the_cache_is_told_of_the_withdrawals_before_the_pointer_is_read() {
    let replica = Replica::new(MemoryCatalog::default(), None);
    *replica.cache.catalog.lock().unwrap() = Some(replica.catalog.clone());
    replica.read();
    replica.read();
    // The reads of the pointer that were made at each refresh.
    assert_eq!(*replica.cache.pointer_reads.lock().unwrap(), [0, 1]);
}

#[test]
fn cch_6_4_a_withdrawal_is_recorded_even_when_the_pointer_cannot_be_read() {
    let replica = Replica::new(MemoryCatalog::default(), None);
    let withdrawal = Withdrawal {
        manifest_id: ManifestId::new(&"a".repeat(32)).unwrap(),
        removed: 3,
    };
    replica
        .cache
        .withdrawn
        .lock()
        .unwrap()
        .push(withdrawal.clone());
    replica.read();
    let recorded = AuditEvent::PublicationWithdrawn(withdrawal);
    assert_eq!(replica.audit.events.lock().unwrap()[0], recorded);
    replica.read();
    let events = replica.audit.events.lock().unwrap();
    assert_eq!(events.iter().filter(|event| **event == recorded).count(), 1);
}
