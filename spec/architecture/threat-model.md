# Threat model

## Purpose

What Accipiter protects, from whom, across which boundaries, and which rule and which test stand
against each threat. It is the one attack catalog across components: the identity catalog
(`behavior/identity/attack-catalog.md`) details the attacks on tokens, and this file refers to it
instead of repeating its rows.

## Depends on

[`components.md`](components.md), [`storage.md`](storage.md), [`secrets-and-keys.md`](secrets-and-keys.md), [`observability.md`](observability.md), [`../behavior/identity/attack-catalog.md`](../behavior/identity/attack-catalog.md), [`../behavior/request-path.md`](../behavior/request-path.md), [`../behavior/errors.md`](../behavior/errors.md), [`../behavior/audit/records.md`](../behavior/audit/records.md), [`../engineering/continuous-integration.md`](../engineering/continuous-integration.md), [`../engineering/testing.md`](../engineering/testing.md).

## THR-1 Assets, adversaries and boundaries

- **THR-1.1.** **Assets.** In order of harm if lost: the business data Accipiter reads and returns; the integrity of the audit log and its seals; the keys (receipt, ticket and seal signing keys, the audit master key, the cache key) and the credentials of the stores and of the issuers; the receipts, as proof of a number; the availability of the service; the active model and the adopted publication, which decide what a number means.
- **THR-1.2.** **Adversaries.** An anonymous client on the network; an authenticated user who tries to see more than their permissions; a compromised or malicious identity provider of the configuration; a client that sends malformed or slow traffic; a party that alters a store (the durable place, the seals place, the Mergus catalog) without Accipiter's keys; an operator or installer (`ornis`) whose configuration change must not go unrecorded; a compromised dependency or build. Out of scope: an adversary with Accipiter's process memory or its keys, and a compromised data store engine, which the operating system and the deployment protect.
- **THR-1.3.** **Trust boundaries.** (1) Each door, between the network and the core; (2) the issuers, whose documents and keys are fetched over HTTPS; (3) the worker processes, whose channel is local (EXD-1.4); (4) the stores: durable, seals and work places, the data stores and the Mergus catalog; (5) the configuration and the secrets directory; (6) the supply chain: dependencies, CI and the release.
- **THR-1.4.** A pull request that adds a component, a trust boundary, an input format or a stored asset updates this file in the same pull request: a threat it opens gets a row below, with the rules that defend it.

## THR-2 Use of the catalog

- **THR-2.1.** Every row of the table "Test cases" below is a threat with the rules that defend it. A row is required, and tested, from the version whose coverage scope holds one of its rules; before that version it is pending. The security gate (RDM-3) runs every required row of this table and of the identity catalog.
- **THR-2.2.** A threat with no defending rule is a specification defect (PRI-15): it is opened as a `spec-defect` issue and added here only with its rule.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Every attack of the identity catalog | As each row of that catalog states | IDN-3.4, IDN-3.6, IDN-3.7 |
| 2 | A client asks for a field, a row or a dataset outside its permissions | Neither the data nor its existence is revealed | ERR-1.7, DIS-1.2, TST-2.4 |
| 3 | A filter value written to inject SQL | Travels as a bound parameter; the SQL of the plan is unchanged | REC-1.3, EXD-5.1 |
| 4 | An altered, replayed or foreign session ticket | Rejected with its exact cause | SES-2.6 |
| 5 | A request whose start record cannot be written | No data leaves | REC-11.2, AUD-1.1 |
| 6 | One record of the audit log altered, removed or reordered in the store | Verification reports the first discrepancy | AUD-6.2, AUD-8.3, AUD-9.3a, AUD-9.9a |
| 7 | The whole chain rewritten consistently from one point | Detected through the seals | AUD-7.3, AUD-8.3 |
| 8 | Seals and audit log configured in the same place or with the same credentials | Accipiter does not start | OPS-2.1 |
| 9 | A stored object with business data read directly from the store | Unreadable | OPS-2.4 |
| 10 | A second writer at an existing record or model pointer | Rejected by the store; nothing overwritten | OPS-2.3, AUD-1.3 |
| 11 | A secrets directory readable by others | Accipiter does not start | OPS-4.1 |
| 12 | A receipt altered after it was signed | Verification fails | RCP-2.3, RCP-4.2 |
| 13 | An engine error that quotes a data value | The value appears in no response, log, trace or audit record | ERR-1.5, ERR-1.6 |
| 14 | An access token, a ticket or a credential searched for in every output after a run | Found nowhere | AUD-1.4, ENG-3.10 |
| 15 | Many connections that send nothing, or send slowly | Closed within the transport limits; other clients are served | API-2.12 |
| 16 | An issuer that does not answer | Only the requests that need it wait; others are served | IDN-4.4 |
| 17 | Failed attempts from many addresses of one IPv6 /64 | Braked as one origin | IDN-11.7 |
| 18 | A query that would run without bound | Stopped by its limits | LIM-1.1 |
| 19 | An audit store that slows down or stops answering | Each waiting request ends `ACC_AUD_UNAVAILABLE` within its longest wait; no data leaves | AUD-6.6 |
| 20 | Malformed input to each door and parser, nightly | No crash and no `ACC_INTERNAL` | TST-2.13 |
| 21 | A Mergus manifest that fails its contract | Not adopted; the pinned publication stays | SES-6.4 |
| 22 | A worker process killed during a query | The request fails with its code; no partial result | PRI-1, EXD-1.4 |
| 23 | An administration action | Recorded with who did it before it is applied | ADM-1.2 |
| 24 | A security advisory published for a dependency after it was approved | An issue names the advisory, the crate and its version by the next day | CIN-2.1 |
| 25 | A release archive altered after publication | Its checksum and attestation do not verify | CIN-4.3 |
| 26 | A personal value used in a filter | Masked in the clear part of the audit record | AUD-4.1 |
| 27 | A cursor that is damaged, invented, of another user or older than a change | `ACC_DIS_CURSOR_INVALID`, or a page of the catalog of who sends it; nothing more is read than for a first page | DIS-2.4b, DIS-4.4b |
| 28 | Hidden elements inferred from positions, order, counts, limits or the records of an answer | Adding a hidden element changes nothing but identifiers of the model, versions and cursors | DIS-1.2, DIS-9.1a, DIS-10.1a |
| 29 | A searched text looked for in every output after a run | Found only in the sealed part of its record | DIS-4.6, DIS-9.4a |
| 30 | The most expensive text the search admits, repeated up to the limit per minute | Answered within the target; other clients are served | DIS-4.5, DIS-1.8 |
| 31 | A catalog in memory asked by a user with the same roles and other attributes | Never shared | DIS-2.5 |
| 32 | A change of the data or of the model that makes a declared field personal | The field is not read; every replica can still start | DIS-9.2, DIS-9.2a |
| 33 | An object of the shared tier altered, copied under another key or engine, or an old one put back after a purge | Never delivered; the first two leave a `security` event | CCH-4.2, CCH-4.3, CCH-7.4 |
| 34 | A lane with lower limits asks for a result that another lane stored | The limits of who asks | CCH-2.4a |
| 35 | The same expensive question from many clients at once, with the cache empty | One execution per replica | REC-9.1 |
| 36 | The stored result of a job asked for after the permissions of its owner were reduced, or by another user | No data; the first is removed | JOB-1.5, JOB-3.2 |
| 37 | A part of a stored result altered, exchanged or taken from another job | Never delivered with a receipt | JOB-1.4a, JOB-3.6 |
| 38 | An agent that receives a `result_ref` in a text and uses it with the token of another person | As a nonexistent one | MCP-4.5, JOB-1.5 |
