# Session: tickets

## Purpose

What a session pins, how its ticket is built and validated, how a session is opened (now or in
the past), described, renewed, closed and expired.

## Depends on

[`publications.md`](publications.md) (SES-6), [`../request-path.md`](../request-path.md) (REC-5), [`../identity/token-validation.md`](../identity/token-validation.md) (IDN-1.1), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-3.3), [`../jobs/background.md`](../jobs/background.md), [`../../executors/clickhouse.md`](../../executors/clickhouse.md), [`../../contracts/session-ticket.md`](../../contracts/session-ticket.md), [`../../doors/api/transport.md`](../../doors/api/transport.md) (API-2.3, API-2.3a), [`../audit/records.md`](../audit/records.md) (AUD-2.5).

Standards this file relies on:

| Standard | For |
|---|---|
| RFC 7515 (JWS) and RFC 7519 (JWT) | Format of the ticket: a signed, self-contained document |
| RFC 8037 (EdDSA, Ed25519) | Signature of the ticket |
| RFC 8725 | Best practices when validating the ticket |
| RFC 7638 | Identifier (`kid`) of a ticket-signing key |

## SES-1 What a session is

- **SES-1.1.** A session pins four things: the model version, the data publication (`manifest_id`), the `reference_time` and the `time_zone`. Every request that presents the ticket uses exactly those four values.
- **SES-1.2.** A session does NOT pin permissions. The identity, the scopes, the roles and the attributes are obtained from the token of each request (`identity/`).
- **SES-1.3.** What a session pins never changes. No operation modifies a session: "renew" creates another.
- **SES-1.4.** Every table of a session is read from one same publication. Accipiter MUST NOT mix tables of two publications in a session or in a request.
- **SES-1.5.** A session belongs to a single environment.
- **SES-1.6.** Accipiter stores no sessions. Everything that defines a session is inside its ticket. The only information stored is the list of closed tickets (SES-7.2).

## SES-2 The ticket

- **SES-2.1.** The ticket is a JWT signed by Accipiter (JWS compact serialization), with the algorithm EdDSA (Ed25519) and the header `typ = "accipiter-session+jwt"`.
- **SES-2.2.** The ticket contains: session identifier, owner, environment, model version, `manifest_id`, `reference_time`, `time_zone`, session kind, instant of issue, expiry and whether the expiry was shortened (table below). It contains no roles, attributes, scopes or business data.
- **SES-2.3.** The key that signs tickets is used for nothing else. It MUST NOT be the key that signs receipts or the one that seals the audit log.
- **SES-2.4.** On receiving a ticket, Accipiter MUST check, in this order: that the list of closed sessions is recent (SES-7.3), maximum size (4 KiB, the bytes of its compact serialization), format (`contracts/session-ticket.md`), `typ`, algorithm (EdDSA only), key by `kid` among its own keys (SES-2.9), signature, issuer (`iss` equal to `identity.resource`), environment (`env` equal to `mergus.environment`), expiry, owner (SES-2.5) and that it is not closed (SES-7.2).
- **SES-2.5.** The owner of the ticket MUST be the identity of the request: the claim `issuer_id` equal to the `id` of the issuer that validated the access token (IDN-2.2), and the claim `sub` equal to the subject of that token. The two are compared as two separate strings, byte for byte, never joined into one text, so that no `id` or subject containing `:` can match another pair. A ticket presented by another identity is rejected.
- **SES-2.6.** Any failure of SES-2.4, except expiry, answers `ACC_SES_TICKET_INVALID`, without stating which check failed. The exact cause is written only to the audit log, as the code of the end record of that request (AUD-2.2), one code per check of SES-2.4: `ACC_SES_TICKET_TOO_LARGE`, `ACC_SES_TICKET_MALFORMED`, `ACC_SES_TICKET_TYPE`, `ACC_SES_TICKET_ALGORITHM`, `ACC_SES_TICKET_KEY_UNKNOWN`, `ACC_SES_TICKET_SIGNATURE`, `ACC_SES_TICKET_ISSUER`, `ACC_SES_TICKET_ENVIRONMENT`, `ACC_SES_TICKET_OWNER` and `ACC_SES_TICKET_CLOSED`; a session route that receives no ticket has the cause `ACC_SES_TICKET_MISSING` (SES-5.7). An expired ticket answers `ACC_SES_EXPIRED`, so that the client knows it must renew it while SES-5.6 allows, or else open a new session.
- **SES-2.7.** The ticket is not an access token. A request with a ticket and without a valid token is rejected by identity (IDN-1.1). Accipiter MUST NOT accept a ticket in the `Authorization` header.
- **SES-2.8.** The ticket MUST NOT be written whole in logs or errors. To correlate, its session identifier is used.
- **SES-2.9.** **Key history and rotation.** The ticket-signing key is `sessions.signing_key` (OPS-4.1a). Its public part is kept in the durable place as one object per key, `session-keys/<kid>.json`, holding `kid`, `x` (the RFC 8037 public key, base64url without padding) and `signs_from` (RFC 3339, UTC, with microseconds: the first instant the key signed), in its RFC 8785 canonical form. A replica writes it only if absent (OPS-2.3) before the first ticket its key signs; a write rejected because the object exists keeps the existing one, and no object is ever rewritten or deleted.
- **SES-2.9a.** **Reading the history.** A replica reads every object under `session-keys/` at start-up and again at each read of the list of closed sessions (SES-7.2, OPS-3.3); a ticket whose `kid` it does not know makes it read `session-keys/<kid>.json` once before it decides. A ticket verifies with the replica's own key, or with another key of the history until its `signs_until` plus twice `max_duration_seconds`, where `signs_until` is the `signs_from` of the next newer key of the history (no limit while there is none): the last ticket the key signed expires at most `max_duration_seconds` after it, and can be renewed for as long again (SES-5.6). The window ends at that instant itself: at and after it, the key is unknown (`ACC_SES_TICKET_KEY_UNKNOWN`). If the read of `session-keys/<kid>.json` for an unknown `kid` fails because the durable place cannot be reached, the request fails with `ACC_OPS_STORAGE_UNAVAILABLE`, not with an invalid ticket, so that the client can try again.
- **SES-2.9b.** **Invalid objects and rotation.** An object under `session-keys/` that is not a valid record is ignored: no ticket verifies with it, and neither the start-up nor the read of the history fails because of it. It is valid when it is the RFC 8785 canonical JSON of exactly `kid`, `signs_from` and `x`, in the forms above, and its `kid` is the thumbprint of its `x` (`contracts/session-ticket.md`). **In 0.4.0** a key is rotated by restarting every replica with a new secret, within `max_duration_seconds` of the first one (ADM-7.3 enters later); a ticket that a retired key signs later than that may be rejected.
- **SES-2.10.** **Format.** The exact form of the header and of the claims, how they are written and how they are read, is in [`../../contracts/session-ticket.md`](../../contracts/session-ticket.md). A header with `crit` is malformed; other header members and claims that the contract does not name are ignored when read and never issued, so that a later version stays readable (ADM-8.3).

## SES-3 Open

- **SES-3.1.** Opening a session requires the scope `accipiter:query` or `accipiter:discover`.
- **SES-3.2.** On opening, the active model and the current publication of the environment at that instant are pinned (SES-6).
- **SES-3.3.** `time_zone`: the one the client requests, if the deployment allows it (`allow_client_time_zone`); if it requests none, the business time zone. Accipiter MUST NOT deduce the time zone from the location, the browser or any other hint. A time zone that is not in the time-zone list is rejected with `ACC_SES_TIME_ZONE_UNKNOWN`. The list is the IANA names of the time-zone data of the DuckDB build (its `icu` extension, EXD-2.4): the column `name` of `pg_timezone_names()`, read once from a worker process at start-up. A name is compared byte for byte, without case folding or alias resolution. Until the list has been read, opening a session answers `ACC_SES_UNAVAILABLE`, and the read is retried at the next opening. Menura offers no public function that validates a name: its own check is part of compiling each query (`EQRY-02`).
- **SES-3.4.** If the client requests a time zone and the deployment does not allow it, the request is rejected with `ACC_SES_TIME_ZONE_NOT_ALLOWED`. It is not replaced silently.
- **SES-3.5.** `reference_time`: the one the client requests, kept as the text it sent. If it requests none: for a current session, the instant of opening according to the injected clock; for a session in the past opened by an instant (`at`, SES-4.1), the text of `at`; opened by `manifest_id`, the `published_at` of that manifest. A default instant is written in UTC with exactly six fractional digits and `Z` (`2026-11-28T12:00:00.000000Z`).
- **SES-3.6.** The duration is `duration_seconds` the client requests or, if it requests none, `default_duration_seconds` (8 hours **[Default]**). A duration above `max_duration_seconds` (24 hours **[Default]**) is reduced to it, and the response says so with `expiry_shortened = true`; it is not rejected. The ticket's `iat` is the instant of opening truncated toward the past to whole seconds, and its `exp` is `iat` plus the duration, before SES-3.7. `max_duration_seconds` is at most 86400 and `default_duration_seconds` at most `max_duration_seconds`; otherwise start-up fails with `ACC_ADM_CONFIG_INVALID` (`value not allowed`, ADM-2.9).
- **SES-3.7.** The expiry of a session MUST NOT exceed the `readable_until` of the manifest it pins (MG-REQ-0255), minus a margin of 1 hour. If that limit is earlier than the expiry of SES-3.6, the session is opened with the expiry at that limit, truncated toward the past to whole seconds, and the response says so (`expiry_shortened = true`). If the margin has already passed, opening fails with `ACC_SES_PUBLICATION_NOT_AVAILABLE`. **[Verified: Mergus specification author, `readable_until` is never shortened, 2026-11-28]**
- **SES-3.8.** The response to opening contains the ticket and the description of the session (SES-5.1).
- **SES-3.9.** If there is no active model or no usable publication, opening fails with the codes of REC-5.3.
- **SES-3.10.** **Body.** The body of `POST /v1/sessions` is optional; without one, every default applies. When present, it is a JSON object with these optional members and no other: `time_zone` (a string, an IANA name), `reference_time` (a string, an RFC 3339 instant with offset, the form of `accipiter.request`, REC-2.7), `duration_seconds` (an integer of at least 1), and, for a session in the past (SES-4.1), at most one of `manifest_id` (a non-empty string) and `at` (a string, an RFC 3339 instant with offset). It is not a contract document: it has no `contract` member, and the ticket is never in it. It is checked with steps 1, 2, 4 and 5 of REC-2.3, with the same codes and `location`; `manifest_id` together with `at` answers `ACC_REC_REQUEST_MALFORMED` with `location` `""`. Its shape is in `doors/api/openapi.yaml`. Opening reads no ticket.
- **SES-3.11.** **Order.** After the body, the token and the scope, opening checks in this order, and the first check that fails answers: the time zone (SES-3.4, then SES-3.3); the active model and the publication (SES-3.9, and for a session in the past SES-4.2); the compatibility of the model (SES-4.4, only in the past); the limit of the expiry (SES-3.7, SES-4.5).

## SES-4 Open in the past

- **SES-4.1.** The client MAY request an earlier publication by its `manifest_id`, or by an instant: in that case the last publication adopted before that instant is taken. Both are looked up in the list of adopted publications (SES-6.6), so every replica gives the same answer. By `manifest_id`, the publication of that entry is taken, whether it is still the current one or was replaced since. By instant, the entry with the greatest `adopted_at` not later than that instant is taken, and between entries with the same `adopted_at`, the one with the greater `manifest_id` in byte order. The instant is compared with `adopted_at`, never with the `published_at` of the manifest: a session in the past sees what Accipiter served at that instant.
- **SES-4.2.** A session can be opened only over a publication Accipiter adopted (SES-6), that is, one with an entry in the list of SES-6.6, and whose versions are still inside the retention window. Otherwise it fails with `ACC_SES_PUBLICATION_NOT_AVAILABLE`: a `manifest_id` without an entry, and an instant earlier than every `adopted_at`, answer that code. So does an entry whose manifest, or a catalog document it names, does not exist when Accipiter reads it from the Mergus catalog. A lookup that cannot reach a store fails with the code of that store, as SES-7.4 states: `ACC_OPS_STORAGE_UNAVAILABLE` for the durable place and `ACC_SES_UNAVAILABLE` for the Mergus catalog.
- **SES-4.3.** A session in the past uses **today's active model** over the data of then, and today's permissions. The ticket marks it with `kind = "past"` and the receipt states it.
- **SES-4.4.** Before opening, the active model is validated against that publication (SES-6.3). If it is not compatible, opening fails with `ACC_SES_MODEL_INCOMPATIBLE`.
- **SES-4.5.** The expiry of a session in the past follows SES-3.7, with the `readable_until` of the chosen publication.
- **SES-4.6.** Live tables have no past: in a session in the past they are read in their current state. The description of the session and the receipt MUST say so.

## SES-5 Describe, news and renew

- **SES-5.1.** **Describe** returns: session identifier, kind, model, `manifest_id`, instant of the publication, `reference_time`, `time_zone`, expiry, and whether it contains live tables (`has_live_tables`: true when some table of the manifest of its publication is a live table, that is, has `live = true` or no `data_token`, RCP-2.3). It returns no physical names and no versions per table. Its `expiry_shortened` is the claim `short` of the ticket, the value given when the ticket was issued. When the entry of the pinned `manifest_id` in the list of adopted publications, the manifest or a catalog document it names does not exist, describe fails with `ACC_SES_PINNED_STATE_GONE`; when the durable place or the Mergus catalog cannot be reached, it fails with the code of that store (SES-7.4).
- **SES-5.2.** **News** states, changing nothing: whether there is a more recent publication, whether there is a more recent active model, and whether the session is still usable. It answers a JSON object with `session_id` (the `jti` of the presented ticket), `changed` (what a renewal at that instant would change, as in SES-5.3, possibly empty) and `usable` (`true` when the ticket is not expired and what it pinned can still be read, SES-7.4; otherwise `false`). When the durable place or the Mergus catalog cannot be reached, news fails with the code of that store (SES-7.4) and answers no `usable`.
- **SES-5.3.** **Renew** opens a new session with the most recent state and returns its ticket together with what changed: data, model or both. `changed` holds `data` when the current publication's `manifest_id` differs from the pinned one and `model` when the active model version differs from the pinned one, in that order. The previous session stays valid until it expires or is closed.
- **SES-5.4.** Renewing keeps the `time_zone` of the previous session. The `reference_time` is the one the client requests or, if it requests none, the instant of the renewal. The duration is `default_duration_seconds`, bounded by SES-3.7. The body of renew is optional and accepts only `reference_time`, in the form of SES-3.10; any other member, `time_zone` and `duration_seconds` included, is unknown (`ACC_REC_REQUEST_MALFORMED`, REC-2.3 step 4).
- **SES-5.5.** Renewing a session in the past produces a normal session, with the most recent state.
- **SES-5.6.** **Expired ticket.** Describe, news and renew accept a ticket that passes every check of SES-2.4 except expiry, while the instant is earlier than its `exp` plus `max_duration_seconds`; later, they answer `ACC_SES_EXPIRED`, and the client opens a new session. News of such a ticket says `usable = false`. Close and the data requests never accept an expired ticket (SES-7.1).
- **SES-5.7.** **Routes.** The routes under `/v1/sessions/current` read the ticket only from the header `Accipiter-Session` (API-2.3); without it they answer `ACC_SES_TICKET_INVALID` (cause `ACC_SES_TICKET_MISSING`). The ticket is checked after the body, the token and the scope. Describe answers the description of SES-5.1, without `ticket` and `changed`. Close answers 204 without a body; a ticket already closed answers `ACC_SES_TICKET_INVALID` and an expired one `ACC_SES_EXPIRED`.

## SES-7 Expire, close and fail

- **SES-7.1.** An expired ticket is rejected with `ACC_SES_EXPIRED`. There is no clock tolerance: the clock is that of Accipiter.
- **SES-7.2.** **Close** adds the identifier of the session to the list of closed sessions, where it stays until its original expiry. A request with a closed ticket is rejected with `ACC_SES_TICKET_INVALID`. The replica that closes the ticket rejects it at once; the others, within `closed_sessions_poll_seconds` at most (5 s by default, OPS-3.3). Only the owner can close its session. Each closed session is one object of the work place, `closed-sessions/<session_id>.json`, whose content is the RFC 8785 canonical JSON of `{"expires_at": <the exp of the ticket, RFC 3339 in UTC with six fractional digits, as `2026-11-28T12:00:00.000000Z`>, "session_id": <the jti of the ticket>}`, written only if absent (OPS-2.3). If the store rejects the write because the object exists, the close succeeds and changes nothing. If the object can be neither written nor read, the close fails with `ACC_OPS_STORAGE_UNAVAILABLE` and the session is not closed. Each replica lists `closed-sessions/` every `closed_sessions_poll_seconds`. A session counts as closed while an object exists under its key, whatever its content. An object is that document when it is a JSON object with exactly the members `expires_at`, in that form, and `session_id`, equal to the `<session_id>` of its key; its bytes need not be canonical. An object that is that document and whose `expires_at` has passed by the injected clock (at or after that instant) is ignored, because the ticket it names has expired, and the replica that finds it at a poll deletes it (OPS-2.5); a failed deletion is not an error and is attempted again at the next poll. An object whose content is not that document keeps counting as closed and is not deleted by Accipiter: the expiry rule of the store removes it. An object that the listing names but whose read fails counts as closed until a later read succeeds; a poll whose listing succeeds is a read of the list for SES-7.3, even if some objects could not be read.
- **SES-7.3.** If a replica cannot read the list of closed sessions for 60 seconds, every request with a ticket MUST fail with `ACC_SES_UNAVAILABLE` until it reads the list again. This check comes first among those of SES-2.4, so a malformed or expired ticket also answers `ACC_SES_UNAVAILABLE` while the list is stale. Tickets are not accepted without a recent list.
- **SES-7.4.** If what was pinned no longer exists (version outside the window, publication or model not kept), the request fails with `ACC_SES_PINNED_STATE_GONE`. Accipiter MUST NOT replace it with something more recent. For a request with a ticket, the triggers are exactly these, checked in this order after those of SES-6.8 and SES-6.9 (a withdrawn publication or model answers its own code): at stage 4, the model version of the ticket is not in the model registry (SES-6.7); the `manifest_id` of the ticket has no entry in the list of adopted publications (SES-6.6); the manifest, or a catalog document it names, does not exist when Accipiter reads it from the Mergus catalog; the `readable_until` of the manifest has passed by the injected clock; and at stage 7, the executor reports that a pinned version no longer exists (`ACC_EXD_VERSION_EXPIRED`, EXD-4.7, EXC-5.5), which the core answers as `ACC_SES_PINNED_STATE_GONE` for a request with a ticket. Only an answer of the store that the object or the version does not exist counts as gone. A store that cannot be reached is not: the request fails with the code of that store, so that the client can try again with the same ticket: the source-unavailable code of the executor (`ACC_EXD_SOURCE_UNAVAILABLE`, EXD-6.7, or `ACC_LIM_SOURCE_CIRCUIT_OPEN`, LIM-9.2) for a data source, `ACC_OPS_STORAGE_UNAVAILABLE` for the durable place and `ACC_SES_UNAVAILABLE` for the Mergus catalog. A request with a ticket is never retried by SES-7.5.
- **SES-7.5.** **Request without a ticket.** It is pinned on its own (REC-5.2). If it fails because what was pinned ceased to exist during the request, Accipiter retries it **once** with the most recent state, provided no data has left toward the client. The only trigger is `ACC_EXD_VERSION_EXPIRED` from stage 7 (EXD-4.7, EXC-5.5), and only when the current publication at that moment is not the one the request pinned; otherwise, or when data has already left, the request fails with that code. The first attempt ends with its end record, with `outcome.status = "error"` and `outcome.code = "ACC_EXD_VERSION_EXPIRED"`. The retry keeps the `request_id`, the identity and the turn of stage 3, and runs stages 4 to 10 again: it pins the active model and the current publication at that moment (REC-5.2) and writes its own start record and end record, with the same `request_id` (AUD-3.5). In the audit log, an end record with `ACC_EXD_VERSION_EXPIRED` followed in its chain by a start record with the same `request_id` is that retry, and the outcome of the request is that of its last end record. The receipt states only the pin of the retry, which produced the result. If the retry fails, its code is the answer: there is no second retry. A header that announces the result columns, such as the schema message that opens an Arrow stream, counts as data that has left: once a door has written it, the request fails with `ACC_EXD_VERSION_EXPIRED` and is not retried. Before that, the retry hands the door the columns of its own plan, which may differ from those of the first attempt, so the client never receives columns other than those of the result it gets (REC-8.5).
- **SES-7.6.** Background jobs keep what was pinned when they were created, even if the ticket expires or is closed while they run (`jobs/background.md`). They also keep their result until it expires, whatever happens to the ticket; what ends them is JOB-3.2 and JOB-3.5.

## SES-8 Known limits

- **SES-8.1.** A live table cannot be pinned. Within a session, two requests over it may give different results. The description of the session states it with `has_live_tables` (SES-5.1), and the receipt of every request that reads a live table states it with the warning `live_tables` (RCP-2.5). A request of that session that reads no live table carries no such warning.
- **SES-8.2.** A data store without earlier versions (ClickHouse) allows no sessions in the past over its tables (`executors/clickhouse.md`).

## Fields, configuration and codes

Content of the ticket (exact form in `contracts/session-ticket.md`):

| Field | Content |
|---|---|
| `iss` | Resource identifier of this Accipiter |
| `jti` | Session identifier (UUID version 7) |
| `issuer_id` | Owner: `id` of the issuer of its access token (SES-2.5) |
| `sub` | Owner: subject of its access token (SES-2.5) |
| `iat`, `exp` | Issue and expiry, NumericDate in whole seconds (SES-3.6) |
| `env` | Environment: the value of `mergus.environment` |
| `model` | Identifier of the model version |
| `manifest` | `manifest_id` of Mergus |
| `ref` | `reference_time` (SES-3.5) |
| `tz` | IANA name |
| `kind` | `current` or `past` |

```toml
business_time_zone = "America/La_Paz"

[sessions]
default_duration_seconds = 28800      # 8 h
max_duration_seconds = 86400          # 24 h
allow_client_time_zone = false
expiry_margin_seconds = 3600          # SES-3.7
publication_poll_seconds = 30
signing_key = "secret:accipiter_session_key"
```

| Code | Rule | Class |
|---|---|---|
| `ACC_SES_TICKET_INVALID` | SES-2.6, SES-7.2 | `invalid_request` |
| `ACC_SES_EXPIRED` | SES-7.1 | `gone` |
| `ACC_SES_TIME_ZONE_UNKNOWN` | SES-3.3 | `invalid_request` |
| `ACC_SES_TIME_ZONE_NOT_ALLOWED` | SES-3.4 | `invalid_request` |
| `ACC_SES_PUBLICATION_NOT_AVAILABLE` | SES-4.2 | `gone` |
| `ACC_SES_MODEL_INCOMPATIBLE` | SES-4.4 | `conflict` |
| `ACC_SES_PINNED_STATE_GONE` | SES-7.4 | `gone` |
| `ACC_SES_UNAVAILABLE` | SES-3.3, SES-7.3, SES-7.4 | `unavailable` |
| `ACC_SES_TICKET_TOO_LARGE` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_MALFORMED` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_TYPE` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_ALGORITHM` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_KEY_UNKNOWN` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_SIGNATURE` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_ISSUER` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_ENVIRONMENT` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_OWNER` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_CLOSED` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |
| `ACC_SES_TICKET_MISSING` | SES-2.6 | None: it is an event, written only to the audit log; the client receives `ACC_SES_TICKET_INVALID` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Mergus publishes during a session | Requests with the ticket give the same figures | SES-1.3 |
| 2 | Another model is activated during a session | Requests with the ticket keep the pinned model | SES-1.3 |
| 3 | A role is taken from the user during the session | The next request no longer sees what that role gave | SES-1.2 |
| 4 | A ticket altered by one character | `ACC_SES_TICKET_INVALID` | SES-2.4 |
| 5 | A ticket of another user | `ACC_SES_TICKET_INVALID`, the same as case 4 | SES-2.5, SES-2.6 |
| 6 | A ticket signed with the receipt key | Rejected | SES-2.3 |
| 7 | A ticket with `alg = none` | Rejected | SES-2.4 |
| 8 | A ticket used as an access token | Rejected by identity | SES-2.7 |
| 9 | A ticket of another environment | Rejected | SES-2.4 |
| 10 | An expired ticket | `ACC_SES_EXPIRED` | SES-7.1 |
| 11 | A closed ticket, used on the same replica and on another | Rejected at once on the same; within 5 s at most on the other | SES-7.2 |
| 12 | The list of closed sessions not read for 61 s | `ACC_SES_UNAVAILABLE` | SES-7.3 |
| 13 | Accipiter restarts | Current tickets keep working | SES-1.6 |
| 14 | Two replicas of Accipiter | The ticket of one works on the other | SES-1.6 |
| 15 | A time zone requested with `allow_client_time_zone = false` | `ACC_SES_TIME_ZONE_NOT_ALLOWED` | SES-3.4 |
| 16 | No time zone in the request | Business time zone, visible in the description | SES-3.3 |
| 17 | A session requested for 8 h when 3 h remain until `readable_until` | Opened with expiry in 2 h, and the response says so | SES-3.7 |
| 18 | A session in the past inside the window | Figures of then, model of today, marked `past` | SES-4.3 |
| 19 | A session in the past outside the window | `ACC_SES_PUBLICATION_NOT_AVAILABLE` | SES-4.2 |
| 20 | A session in the past with a model that requires a new column | `ACC_SES_MODEL_INCOMPATIBLE` | SES-4.4 |
| 21 | What was pinned disappears | `ACC_SES_PINNED_STATE_GONE`; not replaced | SES-7.4 |
| 22 | A request without a ticket whose version disappears during the request | One retry with the most recent state; two start records and two end records with one `request_id`; the receipt states the pin of the retry | SES-7.5 |
| 23 | Renew | A new ticket; the previous one stays valid; states what changed | SES-5.3 |
| 24 | Rotation of the ticket key | Earlier tickets work until they expire | SES-2.9 |
| 25 | Two requests in a session over a live table that changed | Different results, with the warning in the receipt | SES-8.1 |
| 26 | A session requested for 30 h with `max_duration_seconds = 86400` | Opened for 24 h, `expiry_shortened = true` | SES-3.6 |
| 27 | A time zone `Mars/Olympus` with `allow_client_time_zone = true` | `ACC_SES_TIME_ZONE_UNKNOWN` | SES-3.3 |
| 28 | A session in the past by `manifest_id`, without `reference_time` | `reference_time` is the `published_at` of that manifest | SES-3.5 |
| 29 | A body with both `manifest_id` and `at` | `ACC_REC_REQUEST_MALFORMED`, `location` `""` | SES-3.10 |
| 30 | A time zone not allowed and unknown in one request | `ACC_SES_TIME_ZONE_NOT_ALLOWED` | SES-3.11 |
| 31 | A renew body with `time_zone` | `ACC_REC_REQUEST_MALFORMED` on `/time_zone` | SES-5.4 |
| 32 | Renew of a ticket expired 1 h ago; of one expired more than `max_duration_seconds` ago | A new ticket; `ACC_SES_EXPIRED` | SES-5.6 |
| 33 | A ticket of issuer `a` and subject `b:c` presented by issuer `a:b` and subject `c` | `ACC_SES_TICKET_INVALID`, cause `ACC_SES_TICKET_OWNER` | SES-2.5 |
| 34 | A ticket signed by a key retired more than twice `max_duration_seconds` ago | `ACC_SES_TICKET_INVALID`, cause `ACC_SES_TICKET_KEY_UNKNOWN` | SES-2.9 |
| 35 | A ticket signed by the new key of another replica, before this replica reads `session-keys/` again | Accepted | SES-2.9 |
| 36 | A validly signed ticket with an extra claim; one with `crit` | Accepted; `ACC_SES_TICKET_INVALID` | SES-2.10 |
| 37 | Describe without `Accipiter-Session` | `ACC_SES_TICKET_INVALID`, cause `ACC_SES_TICKET_MISSING` | SES-5.7 |
| 38 | Close, then close again | 204; then `ACC_SES_TICKET_INVALID` | SES-5.7 |
| 39 | News after Mergus publishes | `changed = ["data"]`, `usable = true` | SES-5.2 |
| 40 | A malformed ticket while the list of closed sessions has not been read for 61 s | `ACC_SES_UNAVAILABLE` | SES-7.3 |
| 41 | A ticket with an unknown `kid` while the durable place cannot be reached | `ACC_OPS_STORAGE_UNAVAILABLE` | SES-2.9 |
| 42 | An object under `session-keys/` whose `kid` is not the thumbprint of its `x` | Ignored; start-up succeeds; a ticket with that `kid` gives cause `ACC_SES_TICKET_KEY_UNKNOWN` | SES-2.9 |
| 43 | A closed-session object read at exactly its `expires_at`; a retired key used at exactly the end of its window | The object is ignored and deleted; the key is unknown | SES-2.9, SES-7.2 |
| 44 | A closed-session object that is listed but cannot be read; one whose content is not the closed-session document | Both count as closed; the poll counts as a read of the list; Accipiter deletes neither | SES-7.2, SES-7.3 |
| 45 | Describe a session opened with `expiry_shortened = true`; one opened with `duration_seconds = 3600` and not shortened | `expiry_shortened = true`; `expiry_shortened = false` | SES-5.1 |
| 46 | Open in the past by `manifest_id` while the Mergus catalog cannot be reached; while the durable place cannot be reached | `ACC_SES_UNAVAILABLE`; `ACC_OPS_STORAGE_UNAVAILABLE` | SES-4.2 |
| 47 | Describe, then news, of a ticket whose manifest no longer exists in the Mergus catalog | `ACC_SES_PINNED_STATE_GONE`; `usable = false` | SES-5.1, SES-5.2 |
| 48 | A request without a ticket gets `ACC_EXD_VERSION_EXPIRED` after the door wrote the Arrow schema message, and the current publication changed | `ACC_EXD_VERSION_EXPIRED`; no retry | SES-7.5 |
| 49 | The same, before the door wrote anything, and the new active model has other result columns | Retried; the client receives the columns of the retry's plan | SES-7.5 |
