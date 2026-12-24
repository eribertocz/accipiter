//! The session functions behind the core of the test door, and the publication they pin.

use std::sync::Mutex;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{Session, SessionChange};
use accipiter_contracts::{SessionTicket, Uuid};
use accipiter_core::Identity;
use accipiter_core::UtcTimestamp;
use accipiter_core::interfaces::{
    ActiveModel, AdoptedPublication, CatalogDocuments, ManifestId, ModelVersion, PinRefusal,
    Pinned, PortFuture, PublicationManifest, RequestedPin, SessionAnswer, SessionNews,
    SessionOperation, SessionPin, SessionRecord, SessionRefusal, SessionReply, Sessions,
};

use super::{CLOSED_TICKET, PRESENTED_ID, SESSION_ID};

/// The session functions behind the core: they keep each call, answer a fixed session, and
/// refuse a missing ticket and [`CLOSED_TICKET`] as the session component does (SES-5.7,
/// SES-7.2).
#[derive(Default)]
pub struct TestSessions {
    calls: Mutex<Vec<(SessionOperation, Option<String>)>>,
}

impl TestSessions {
    /// Every call: the function and the ticket it received.
    pub fn calls(&self) -> Vec<(SessionOperation, Option<String>)> {
        self.calls.lock().unwrap().clone()
    }

    fn session(with_ticket: bool, changed: bool) -> Box<Session> {
        let mut value = serde_json::json!({
            "contract": "accipiter.session",
            "contract_version": "1.0.0",
            "session_id": SESSION_ID,
            "kind": "current",
            "model": "a".repeat(64),
            "manifest_id": "4bf92f3577b34da6a3ce929d0e0e4736",
            "published_at": "2026-11-29T12:00:00.000Z",
            "reference_time": "2026-11-30T12:00:00.000000Z",
            "time_zone": "UTC",
            "expires_at": "2026-11-30T20:00:00Z",
            "expiry_shortened": false,
            "has_live_tables": true
        });
        if with_ticket {
            value["ticket"] = serde_json::json!("issued-ticket");
        }
        if changed {
            value["changed"] = serde_json::json!(["data"]);
        }
        Box::new(accipiter_contracts::read_value(&value).unwrap())
    }

    fn record(presented: bool) -> SessionRecord {
        SessionRecord {
            session_id: Uuid::try_from(SESSION_ID.to_owned()).unwrap(),
            pinned: Pinned {
                model: "a".repeat(64),
                manifest_id: "4bf92f3577b34da6a3ce929d0e0e4736".to_owned(),
                reference_time: "2026-11-30T12:00:00.000000Z".to_owned(),
                time_zone: "UTC".to_owned(),
            },
            presented: presented.then(|| Uuid::try_from(PRESENTED_ID.to_owned()).unwrap()),
        }
    }
}

impl Sessions for TestSessions {
    fn answer<'a>(
        &'a self,
        _owner: &'a Identity,
        operation: &'a SessionOperation,
        ticket: Option<&'a SessionTicket>,
    ) -> PortFuture<'a, Result<SessionAnswer, SessionRefusal>> {
        let text = ticket.map(|ticket| ticket.as_str().to_owned());
        self.calls
            .lock()
            .unwrap()
            .push((operation.clone(), text.clone()));
        let invalid = |exact| SessionRefusal {
            code: ErrorCode::SesTicketInvalid,
            exact,
        };
        let answer = match (operation, text.as_deref()) {
            (SessionOperation::Open(_), _) => Ok((
                SessionReply::Session(Self::session(true, false)),
                Self::record(false),
            )),
            (_, None) => Err(invalid("ACC_SES_TICKET_MISSING")),
            (_, Some(text)) if text == SessionTicket::unreadable().as_str() => {
                Err(invalid("ACC_SES_TICKET_MALFORMED"))
            }
            (_, Some(CLOSED_TICKET)) => Err(invalid("ACC_SES_TICKET_CLOSED")),
            (SessionOperation::Describe, _) => Ok((
                SessionReply::Session(Self::session(false, false)),
                Self::record(false),
            )),
            (SessionOperation::News, _) => Ok((
                SessionReply::News(SessionNews {
                    session_id: Uuid::try_from(SESSION_ID.to_owned()).unwrap(),
                    changed: vec![SessionChange::Data],
                    usable: true,
                }),
                Self::record(false),
            )),
            (SessionOperation::Renew(_), _) => Ok((
                SessionReply::Session(Self::session(true, true)),
                Self::record(true),
            )),
            (SessionOperation::Close, _) => Ok((SessionReply::Closed, Self::record(false))),
            (SessionOperation::Summary, _) => {
                Ok((SessionReply::SummaryAccepted, Self::record(false)))
            }
        };
        Box::pin(async move { answer.map(|(reply, record)| SessionAnswer { reply, record }) })
    }

    fn pin<'a>(
        &'a self,
        _owner: &'a Identity,
        ticket: &'a SessionTicket,
        _requested: RequestedPin<'a>,
    ) -> PortFuture<'a, Result<SessionPin, PinRefusal>> {
        let refused = |exact| {
            Err(PinRefusal::from(SessionRefusal {
                code: ErrorCode::SesTicketInvalid,
                exact,
            }))
        };
        let pinned = if *ticket == SessionTicket::unreadable() {
            refused("ACC_SES_TICKET_MALFORMED")
        } else if ticket.as_str() == CLOSED_TICKET {
            refused("ACC_SES_TICKET_CLOSED")
        } else {
            Ok(SessionPin {
                session_id: Uuid::try_from(SESSION_ID.to_owned()).unwrap(),
                model: ActiveModel::new(
                    ModelVersion::new(&"a".repeat(64)).unwrap(),
                    UtcTimestamp::from_unix_nanoseconds(0),
                    b"m".to_vec(),
                ),
                publication: publication(),
                reference_time: "2026-11-30T12:00:00.000000Z".to_owned().try_into().unwrap(),
                time_zone: "UTC".to_owned(),
                past: false,
            })
        };
        Box::pin(async move { pinned })
    }
}

/// The adopted publication of the test door, whose one table is live.
pub fn publication() -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec()),
    )
    .with_manifest(PublicationManifest {
        published_at: "2026-11-28T06:00:00Z".to_owned().try_into().unwrap(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
        tables: Vec::new(),
    })
}
