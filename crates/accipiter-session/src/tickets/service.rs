//! Issuing and validating tickets, and closing sessions, for one replica (SES-2, SES-7.1 to
//! SES-7.3).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_contracts::base64;
use accipiter_contracts::codes::TicketCause;
use accipiter_contracts::{SessionTicket, Timestamp, Uuid};
use accipiter_ports::{
    Clock, IssuerId, ObjectStore, Randomness, StoreError, Subject, WorkStore, generate_request_id,
};

use super::closed::{self, ClosedList};
use super::form::{self, ALGORITHM, ReadTicket, SessionKind, TICKET_TYPE, TicketClaims};
use super::history::{self, KeyHistory};
use super::key::{TicketKey, public_key, verifies};
use super::rejection::{IssueError, TicketRejection};
use super::time;

/// The largest ticket, in bytes of its compact serialization (SES-2.4).
const MAXIMUM_TICKET_BYTES: usize = 4096;

/// What tickets are checked against: the configuration of this Accipiter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketSettings {
    /// `identity.resource`: the `iss` of every ticket.
    pub resource: String,
    /// `mergus.environment`: the `env` of every ticket (SES-1.5).
    pub environment: String,
    /// `sessions.max_duration_seconds` (SES-2.9).
    pub max_duration_seconds: u32,
    /// `deployment.closed_sessions_poll_seconds`, as a duration (OPS-3.3).
    pub closed_sessions_poll: Duration,
}

/// What a new ticket pins and who owns it (SES-2.2). The issue and expiry are decided by the
/// opening of the session (SES-3.6, SES-3.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDescription {
    /// The issuer of the owner's access token.
    pub issuer_id: IssuerId,
    /// The subject of the owner's access token.
    pub subject: Subject,
    /// The pinned model version.
    pub model: String,
    /// The pinned `manifest_id`.
    pub manifest: String,
    /// The `reference_time`.
    pub reference_time: Timestamp,
    /// The IANA name of the time zone.
    pub time_zone: String,
    /// Current or past.
    pub kind: SessionKind,
    /// The instant of issue, in whole seconds since the Unix epoch.
    pub issued_at: i64,
    /// The expiry, in whole seconds since the Unix epoch; after `issued_at`.
    pub expires_at: i64,
    /// Whether the expiry is earlier than the requested or default duration gives (SES-3.6,
    /// SES-3.7).
    pub expiry_shortened: bool,
}

/// A ticket just issued, with its claims. `Debug` hides the ticket (SES-2.8).
#[derive(Debug, Clone)]
pub struct IssuedTicket {
    /// The signed ticket.
    pub ticket: SessionTicket,
    /// What it holds.
    pub claims: TicketClaims,
}

/// A ticket that passed the checks of SES-2.4, with whether it has expired, which only the
/// window of SES-5.6 lets pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidTicket {
    /// What it holds.
    pub claims: TicketClaims,
    /// Whether its expiry has passed.
    pub expired: bool,
}

/// Whether an expired ticket is rejected, or accepted inside the window of SES-5.6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expiry {
    Rejected,
    Window,
}

/// The tickets of one replica: its key, its key history and its list of closed sessions.
pub struct SessionTickets<D, W> {
    key: TicketKey,
    own_public: Vec<u8>,
    settings: TicketSettings,
    durable: D,
    work: W,
    clock: Arc<dyn Clock>,
    randomness: Arc<dyn Randomness>,
    key_published: AtomicBool,
    history: Mutex<KeyHistory>,
    closed: Mutex<ClosedList>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<D: ObjectStore, W: WorkStore> SessionTickets<D, W> {
    /// The tickets of a replica that signs with `key`, keeps its key history in `durable` and
    /// its list of closed sessions in `work`. It reads the history and the list once, as at
    /// start-up (SES-2.9, SES-7.2); a list that cannot be read stays stale (SES-7.3).
    ///
    /// # Errors
    ///
    /// The failure of the listing of the history.
    pub async fn start(
        key: TicketKey,
        settings: TicketSettings,
        durable: D,
        work: W,
        clock: Arc<dyn Clock>,
        randomness: Arc<dyn Randomness>,
    ) -> Result<Self, StoreError> {
        let own_public = public_key(key.x()).ok_or(StoreError::Unavailable)?;
        let tickets = Self {
            key,
            own_public,
            settings,
            durable,
            work,
            clock,
            randomness,
            key_published: AtomicBool::new(false),
            history: Mutex::new(KeyHistory::default()),
            closed: Mutex::new(ClosedList::default()),
        };
        tickets.read_history().await?;
        tickets.poll_closed().await;
        Ok(tickets)
    }

    async fn read_history(&self) -> Result<(), StoreError> {
        let records = history::read_history(&self.durable).await?;
        let mut history = lock(&self.history);
        for record in records {
            history.insert(record);
        }
        Ok(())
    }

    async fn poll_closed(&self) {
        let now = self.clock.now_monotonic();
        lock(&self.closed).attempted(now);
        if let Some(closures) = closed::read_closures(&self.work, self.clock.now_utc()).await {
            lock(&self.closed).read(closures, now);
        }
    }

    /// Reads the list of closed sessions and the key history again (SES-7.2, SES-2.9). A
    /// failure is not an error: the list stays as it was and grows stale (SES-7.3).
    pub async fn poll(&self) {
        self.poll_closed().await;
        let _ = self.read_history().await;
    }

    /// Polls when `closed_sessions_poll` has passed on the injected clock since the last poll
    /// (OPS-3.3); returns whether it did. The program calls it on a timer.
    pub async fn poll_if_due(&self) -> bool {
        let due = lock(&self.closed).poll_due(
            self.clock.now_monotonic(),
            self.settings.closed_sessions_poll,
        );
        if due {
            self.poll().await;
        }
        due
    }

    /// Issues the ticket of `description` (SES-2.1, SES-2.2): a JWS signed with the ticket key,
    /// whose `jti` is a new UUID version 7 of the injected clock and randomness (ENG-4.2). The
    /// public key is written to the history first, the first time (SES-2.9).
    ///
    /// # Errors
    ///
    /// [`IssueError::Description`] when the expiry is not after the issue;
    /// [`IssueError::KeyHistory`] when the history cannot take the key; otherwise
    /// [`IssueError::Identifier`] or [`IssueError::Internal`].
    pub async fn issue(
        &self,
        description: &SessionDescription,
    ) -> Result<IssuedTicket, IssueError> {
        if description.expires_at <= description.issued_at || description.issued_at < 0 {
            return Err(IssueError::Description);
        }
        self.publish_key().await.map_err(IssueError::KeyHistory)?;
        let identifier = generate_request_id(self.clock.as_ref(), self.randomness.as_ref())
            .map_err(IssueError::Identifier)?;
        let claims = TicketClaims {
            issuer: self.settings.resource.clone(),
            session_id: Uuid::from(identifier),
            issuer_id: description.issuer_id.as_str().to_owned(),
            subject: description.subject.as_str().to_owned(),
            issued_at: description.issued_at,
            expires_at: description.expires_at,
            environment: self.settings.environment.clone(),
            model: description.model.clone(),
            manifest: description.manifest.clone(),
            reference_time: description.reference_time.clone(),
            time_zone: description.time_zone.clone(),
            kind: description.kind,
            expiry_shortened: description.expiry_shortened,
        };
        let ticket = self.sign(&claims).ok_or(IssueError::Internal)?;
        Ok(IssuedTicket { ticket, claims })
    }

    async fn publish_key(&self) -> Result<(), StoreError> {
        if self.key_published.load(Ordering::Acquire) {
            return Ok(());
        }
        let record = history::publish(&self.durable, &self.key, self.clock.now_utc()).await?;
        lock(&self.history).insert(record);
        self.key_published.store(true, Ordering::Release);
        Ok(())
    }

    fn sign(&self, claims: &TicketClaims) -> Option<SessionTicket> {
        let header = form::header(self.key.kid())?;
        let payload = accipiter_contracts::canonical::canonical_json(&claims.to_value()).ok()?;
        let signing_input = format!(
            "{}.{}",
            base64::encode_url(header.as_bytes()),
            base64::encode_url(payload.as_bytes())
        );
        let signature = base64::encode_url(&self.key.sign(signing_input.as_bytes()));
        SessionTicket::try_from(format!("{signing_input}.{signature}")).ok()
    }

    /// Validates `ticket` for the identity `issuer_id` and `subject` of the request, with the
    /// checks of SES-2.4 in their order, the recent list of closed sessions first (SES-7.3).
    ///
    /// # Errors
    ///
    /// The first check that fails, as a [`TicketRejection`].
    pub async fn validate(
        &self,
        ticket: &SessionTicket,
        issuer_id: &IssuerId,
        subject: &Subject,
    ) -> Result<TicketClaims, TicketRejection> {
        let valid = self
            .validate_with(ticket, issuer_id, subject, Expiry::Rejected)
            .await?;
        Ok(valid.claims)
    }

    /// Validates `ticket` as [`SessionTickets::validate`] does, except that an expired ticket
    /// passes the checks after expiry while the instant is earlier than its `exp` plus
    /// `max_duration_seconds`: what describe, news and renew accept (SES-5.6).
    ///
    /// # Errors
    ///
    /// The first check that fails, as a [`TicketRejection`]; `ACC_SES_EXPIRED` after the
    /// window.
    pub async fn validate_expired_window(
        &self,
        ticket: &SessionTicket,
        issuer_id: &IssuerId,
        subject: &Subject,
    ) -> Result<ValidTicket, TicketRejection> {
        self.validate_with(ticket, issuer_id, subject, Expiry::Window)
            .await
    }

    async fn validate_with(
        &self,
        ticket: &SessionTicket,
        issuer_id: &IssuerId,
        subject: &Subject,
        expiry: Expiry,
    ) -> Result<ValidTicket, TicketRejection> {
        if lock(&self.closed).is_stale(self.clock.now_monotonic()) {
            return Err(TicketRejection::Unavailable);
        }
        let read = check_form(ticket)?;
        let public = self.key_of(&read.kid).await?;
        if !verifies(&public, read.signing_input.as_bytes(), &read.signature) {
            return Err(TicketRejection::Invalid(TicketCause::Signature));
        }
        self.check_values(read.claims, issuer_id, subject, expiry)
    }

    /// The public key of `kid`, if it may verify now (SES-2.9): the own key, or a key of the
    /// history inside its window, read once from the durable place when unknown.
    async fn key_of(&self, kid: &str) -> Result<Vec<u8>, TicketRejection> {
        if kid == self.key.kid() {
            return Ok(self.own_public.clone());
        }
        let known = lock(&self.history).get(kid).is_some();
        if !known {
            let record = history::read_record(&self.durable, kid)
                .await
                .map_err(TicketRejection::Storage)?;
            lock(&self.history).extend(record);
        }
        let history = lock(&self.history);
        let now = self.clock.now_utc();
        history
            .get(kid)
            .filter(|_| history.in_window(kid, now, self.settings.max_duration_seconds))
            .map(|record| record.public().to_vec())
            .ok_or(TicketRejection::Invalid(TicketCause::KeyUnknown))
    }

    /// The checks of SES-2.4 after the signature: issuer, environment, expiry, owner and that
    /// the session is not closed.
    fn check_values(
        &self,
        claims: TicketClaims,
        issuer_id: &IssuerId,
        subject: &Subject,
        expiry: Expiry,
    ) -> Result<ValidTicket, TicketRejection> {
        let invalid = TicketRejection::Invalid;
        let now = self.clock.now_utc();
        let expired = now >= time::from_seconds(claims.expires_at);
        let window_end = claims
            .expires_at
            .saturating_add(i64::from(self.settings.max_duration_seconds));
        let past_window = now >= time::from_seconds(window_end);
        if claims.issuer != self.settings.resource {
            Err(invalid(TicketCause::Issuer))
        } else if claims.environment != self.settings.environment {
            Err(invalid(TicketCause::Environment))
        } else if expired && (expiry == Expiry::Rejected || past_window) {
            Err(TicketRejection::Expired)
        } else if claims.issuer_id.as_bytes() != issuer_id.as_str().as_bytes()
            || claims.subject.as_bytes() != subject.as_str().as_bytes()
        {
            Err(invalid(TicketCause::Owner))
        } else if lock(&self.closed).is_closed(claims.session_id.as_str(), now) {
            Err(invalid(TicketCause::Closed))
        } else {
            Ok(ValidTicket { claims, expired })
        }
    }

    /// Closes the session of `claims`, validated for its owner: this replica rejects its
    /// ticket at once, the others after their next poll (SES-7.2, OPS-3.3).
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when its object can be neither written nor read; the
    /// session is then not closed.
    pub async fn close(&self, claims: &TicketClaims) -> Result<(), StoreError> {
        let expires_at = time::from_seconds(claims.expires_at);
        closed::close(&self.work, claims.session_id.as_str(), expires_at).await?;
        lock(&self.closed).add(claims.session_id.as_str(), expires_at);
        Ok(())
    }
}

/// The checks of SES-2.4 that need no key: size, format, `typ` and algorithm.
fn check_form(ticket: &SessionTicket) -> Result<ReadTicket, TicketRejection> {
    let invalid = TicketRejection::Invalid;
    if ticket.as_str().len() > MAXIMUM_TICKET_BYTES {
        return Err(invalid(TicketCause::TooLarge));
    }
    let read = form::read(ticket.as_str()).ok_or(invalid(TicketCause::Malformed))?;
    if read.ticket_type != TICKET_TYPE {
        return Err(invalid(TicketCause::Type));
    }
    if read.algorithm != ALGORITHM {
        return Err(invalid(TicketCause::Algorithm));
    }
    Ok(read)
}
