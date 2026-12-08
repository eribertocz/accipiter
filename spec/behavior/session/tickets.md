# Session: tickets

## Purpose

What a session pins, how its ticket is built and validated, how a session is opened (now or in
the past), described, renewed, closed and expired.

## Depends on

[`publications.md`](publications.md) (SES-6), [`../request-path.md`](../request-path.md) (REC-5), [`../identity/token-validation.md`](../identity/token-validation.md) (IDN-1.1), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-3.3), [`../jobs/background.md`](../jobs/background.md), [`../../executors/clickhouse.md`](../../executors/clickhouse.md).

Standards this file relies on:

| Standard | For |
|---|---|
| RFC 7515 (JWS) and RFC 7519 (JWT) | Format of the ticket: a signed, self-contained document |
| RFC 8037 (EdDSA, Ed25519) | Signature of the ticket |
| RFC 8725 | Best practices when validating the ticket |

## SES-1 What a session is

- **SES-1.1.** A session pins four things: the model version, the data publication (`manifest_id`), the `reference_time` and the `time_zone`. Every request that presents the ticket uses exactly those four values.
- **SES-1.2.** A session does NOT pin permissions. The identity, the scopes, the roles and the attributes are obtained from the token of each request (`identity/`).
- **SES-1.3.** What a session pins never changes. No operation modifies a session: "renew" creates another.
- **SES-1.4.** Every table of a session is read from one same publication. Accipiter MUST NOT mix tables of two publications in a session or in a request.
- **SES-1.5.** A session belongs to a single environment.
- **SES-1.6.** Accipiter stores no sessions. Everything that defines a session is inside its ticket. The only information stored is the list of closed tickets (SES-7.2).

## SES-2 The ticket

- **SES-2.1.** The ticket is a JWT signed by Accipiter (JWS compact serialization), with the algorithm EdDSA (Ed25519) and the header `typ = "accipiter-session+jwt"`.
- **SES-2.2.** The ticket contains: session identifier, owner, environment, model version, `manifest_id`, `reference_time`, `time_zone`, session kind, instant of issue and expiry (table below). It contains no roles, attributes, scopes or business data.
- **SES-2.3.** The key that signs tickets is used for nothing else. It MUST NOT be the key that signs receipts or the one that seals the audit log.
- **SES-2.4.** On receiving a ticket, Accipiter MUST check, in this order: maximum size (4 KiB), format, `typ`, algorithm (EdDSA only), key by `kid` among its own current keys, signature, issuer (this Accipiter), environment, expiry, owner (SES-2.5) and that it is not closed (SES-7.2).
- **SES-2.5.** The owner of the ticket MUST be the identity of the request: same `issuer_id` and same `subject`. A ticket presented by another identity is rejected.
- **SES-2.6.** Any failure of SES-2.4, except expiry, answers `ACC_SES_TICKET_INVALID`, without stating which check failed. The exact code is written to the audit log. An expired ticket answers `ACC_SES_EXPIRED`, so that the client knows it must renew.
- **SES-2.7.** The ticket is not an access token. A request with a ticket and without a valid token is rejected by identity (IDN-1.1). Accipiter MUST NOT accept a ticket in the `Authorization` header.
- **SES-2.8.** The ticket MUST NOT be written whole in logs or errors. To correlate, its session identifier is used.
- **SES-2.9.** **Key rotation.** A retired ticket-signing key keeps being accepted for verification until the last ticket it could have signed expires (the maximum session duration). Then it is removed.

## SES-3 Open

- **SES-3.1.** Opening a session requires the scope `accipiter:query` or `accipiter:discover`.
- **SES-3.2.** On opening, the active model and the current publication of the environment at that instant are pinned (SES-6).
- **SES-3.3.** `time_zone`: the one the client requests, if the deployment allows it (`allow_client_time_zone`); if it requests none, the business time zone. Accipiter MUST NOT deduce the time zone from the location, the browser or any other hint. A time zone that is not in the time-zone data of the engine is rejected with `ACC_SES_TIME_ZONE_UNKNOWN`.
- **SES-3.4.** If the client requests a time zone and the deployment does not allow it, the request is rejected with `ACC_SES_TIME_ZONE_NOT_ALLOWED`. It is not replaced silently.
- **SES-3.5.** `reference_time`: the one the client requests; if it requests none, the instant of opening according to the injected clock, with microsecond precision.
- **SES-3.6.** The duration is the one the client requests, bounded by the configured maximum. 8 hours by default; 24 hours at most **[Default]**.
- **SES-3.7.** The expiry of a session MUST NOT exceed the `readable_until` of the manifest it pins (MG-REQ-0255), minus a margin of 1 hour. If that limit is earlier than the requested duration, the session is opened with the expiry shortened and the response says so. If the margin has already passed, opening fails with `ACC_SES_PUBLICATION_NOT_AVAILABLE`. **[Verified: Mergus specification author, `readable_until` is never shortened, 2026-11-28]**
- **SES-3.8.** The response to opening contains the ticket and the description of the session (SES-5.1).
- **SES-3.9.** If there is no active model or no usable publication, opening fails with the codes of REC-5.3.

## SES-4 Open in the past

- **SES-4.1.** The client MAY request an earlier publication by its `manifest_id`, or by an instant: in that case the last publication adopted before that instant is taken. Both are looked up in the list of adopted publications (SES-6.6), so every replica gives the same answer. By `manifest_id`, the publication of that entry is taken, whether it is still the current one or was replaced since. By instant, the entry with the greatest `adopted_at` not later than that instant is taken, and between entries with the same `adopted_at`, the one with the greater `manifest_id` in byte order. The instant is compared with `adopted_at`, never with the `published_at` of the manifest: a session in the past sees what Accipiter served at that instant.
- **SES-4.2.** A session can be opened only over a publication Accipiter adopted (SES-6), that is, one with an entry in the list of SES-6.6, and whose versions are still inside the retention window. Otherwise it fails with `ACC_SES_PUBLICATION_NOT_AVAILABLE`: a `manifest_id` without an entry, and an instant earlier than every `adopted_at`, answer that code.
- **SES-4.3.** A session in the past uses **today's active model** over the data of then, and today's permissions. The ticket marks it with `kind = "past"` and the receipt states it.
- **SES-4.4.** Before opening, the active model is validated against that publication (SES-6.3). If it is not compatible, opening fails with `ACC_SES_MODEL_INCOMPATIBLE`.
- **SES-4.5.** The expiry of a session in the past follows SES-3.7, with the `readable_until` of the chosen publication.
- **SES-4.6.** Live tables have no past: in a session in the past they are read in their current state. The description of the session and the receipt MUST say so.

## SES-5 Describe, news and renew

- **SES-5.1.** **Describe** returns: session identifier, kind, model, `manifest_id`, instant of the publication, `reference_time`, `time_zone`, expiry, and whether it contains live tables. It returns no physical names and no versions per table.
- **SES-5.2.** **News** states, changing nothing: whether there is a more recent publication, whether there is a more recent active model, and whether the session is still usable.
- **SES-5.3.** **Renew** opens a new session with the most recent state and returns its ticket together with what changed: data, model or both. The previous session stays valid until it expires or is closed.
- **SES-5.4.** Renewing keeps the `time_zone` of the previous session. The `reference_time` is the one the client requests or, if it requests none, the instant of the renewal.
- **SES-5.5.** Renewing a session in the past produces a normal session, with the most recent state.

## SES-7 Expire, close and fail

- **SES-7.1.** An expired ticket is rejected with `ACC_SES_EXPIRED`. There is no clock tolerance: the clock is that of Accipiter.
- **SES-7.2.** **Close** adds the identifier of the session to the list of closed sessions, where it stays until its original expiry. A request with a closed ticket is rejected with `ACC_SES_TICKET_INVALID`. The replica that closes the ticket rejects it at once; the others, within `closed_sessions_poll_seconds` at most (5 s by default, OPS-3.3). Only the owner can close its session. Each closed session is one object of the work place, `closed-sessions/<session_id>.json`, whose content is the RFC 8785 canonical JSON of `{"expires_at": <the exp of the ticket, RFC 3339 in UTC>, "session_id": <the jti of the ticket>}`, written only if absent (OPS-2.3). If the store rejects the write because the object exists, the close succeeds and changes nothing. If the object can be neither written nor read, the close fails with `ACC_OPS_STORAGE_UNAVAILABLE` and the session is not closed. Each replica lists `closed-sessions/` every `closed_sessions_poll_seconds`. A session counts as closed while an object exists under its key, whatever its content. An object whose `expires_at` has passed by the injected clock is ignored, because the ticket it names has expired, and the replica that finds it at a poll deletes it (OPS-2.5); a failed deletion is not an error and is attempted again at the next poll. An object whose content is not that document keeps counting as closed and is not deleted by Accipiter: the expiry rule of the store removes it.
- **SES-7.3.** If a replica cannot read the list of closed sessions for 60 seconds, every request with a ticket MUST fail with `ACC_SES_UNAVAILABLE` until it reads the list again. Tickets are not accepted without a recent list.
- **SES-7.4.** If what was pinned no longer exists (version outside the window, publication or model not kept), the request fails with `ACC_SES_PINNED_STATE_GONE`. Accipiter MUST NOT replace it with something more recent. For a request with a ticket, the triggers are exactly these, checked in this order after those of SES-6.8 and SES-6.9 (a withdrawn publication or model answers its own code): at stage 4, the model version of the ticket is not in the model registry (SES-6.7); the `manifest_id` of the ticket has no entry in the list of adopted publications (SES-6.6); the manifest, or a catalog document it names, does not exist when Accipiter reads it from the Mergus catalog; the `readable_until` of the manifest has passed by the injected clock; and at stage 7, the executor reports that a pinned version no longer exists (`ACC_EXD_VERSION_EXPIRED`, EXD-4.7, EXC-5.5), which the core answers as `ACC_SES_PINNED_STATE_GONE` for a request with a ticket. Only an answer of the store that the object or the version does not exist counts as gone. A store that cannot be reached is not: the request fails with the code of that store, so that the client can try again with the same ticket: the source-unavailable code of the executor (`ACC_EXD_SOURCE_UNAVAILABLE`, EXD-6.7, or `ACC_LIM_SOURCE_CIRCUIT_OPEN`, LIM-9.2) for a data source, `ACC_OPS_STORAGE_UNAVAILABLE` for the durable place and `ACC_SES_UNAVAILABLE` for the Mergus catalog. A request with a ticket is never retried by SES-7.5.
- **SES-7.5.** **Request without a ticket.** It is pinned on its own (REC-5.2). If it fails because what was pinned ceased to exist during the request, Accipiter retries it **once** with the most recent state, provided no data has left toward the client. The only trigger is `ACC_EXD_VERSION_EXPIRED` from stage 7 (EXD-4.7, EXC-5.5), and only when the current publication at that moment is not the one the request pinned; otherwise, or when data has already left, the request fails with that code. The first attempt ends with its end record, with `outcome.status = "error"` and `outcome.code = "ACC_EXD_VERSION_EXPIRED"`. The retry keeps the `request_id`, the identity and the turn of stage 3, and runs stages 4 to 10 again: it pins the active model and the current publication at that moment (REC-5.2) and writes its own start record and end record, with the same `request_id` (AUD-3.5). In the audit log, an end record with `ACC_EXD_VERSION_EXPIRED` followed in its chain by a start record with the same `request_id` is that retry, and the outcome of the request is that of its last end record. The receipt states only the pin of the retry, which produced the result. If the retry fails, its code is the answer: there is no second retry.
- **SES-7.6.** Background jobs keep what was pinned when they were created, even if the ticket expires or is closed while they run (`jobs/background.md`).

## SES-8 Known limits

- **SES-8.1.** A live table cannot be pinned. Within a session, two requests over it may give different results. The description of the session and every receipt state it.
- **SES-8.2.** A data store without earlier versions (ClickHouse) allows no sessions in the past over its tables (`executors/clickhouse.md`).

## Fields, configuration and codes

Content of the ticket:

| Field | Content |
|---|---|
| `iss` | Resource identifier of this Accipiter |
| `jti` | Session identifier (UUID version 7) |
| `sub` | Owner: `<issuer_id>:<sub>` |
| `iat`, `exp` | Issue and expiry |
| `env` | Environment |
| `model` | Identifier of the model version |
| `manifest` | `manifest_id` of Mergus |
| `ref` | `reference_time`, RFC 3339 with microseconds |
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
| `ACC_SES_UNAVAILABLE` | SES-7.3 | `unavailable` |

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
