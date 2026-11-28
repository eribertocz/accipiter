# Glossary

## Purpose

The fixed meaning of the terms this specification uses. A term is always written the same way;
a synonym is a defect of the specification.

## Depends on

Nothing. Each entry names the file that states its rules.

## Terms

| Term | Meaning | Stated in |
|---|---|---|
| **Access token** | The OAuth 2.1 token a caller presents; the only way to identify oneself | `behavior/identity/token-validation.md` |
| **Adopt** | To start using a publication of Mergus for new sessions and requests | `behavior/session/publications.md` |
| **Audit log** | The record of everything Accipiter was asked and what it answered: a hash chain per replica, with signed seals | `behavior/audit/` |
| **Audit record** | One entry of the audit log. Every request has a start record and an end record | `behavior/audit/records.md` |
| **Ceiling** | The most an issuer may grant: scopes, roles and attributes beyond it are ignored | `behavior/identity/scopes-and-claims.md` |
| **Circuit breaker** | The mechanism that stops sending requests to a data store that keeps failing | `behavior/limits/circuit-breaker.md` |
| **Core** | The part of Accipiter that holds all behavior; the doors only translate protocols | `architecture/components.md` |
| **Coverage scope** | The list of rules a version must implement and test | `roadmap.md` (RDM-3.2) |
| **Door** | One of the three protocols through which Accipiter is reached: API, MCP and SQL | `doors/` |
| **Executor** | The component that runs compiled SQL on one engine: DuckDB or ClickHouse | `executors/` |
| **Fingerprint** | The order-independent hash of a result (LtHash32), carried by the receipt | `behavior/receipt/result-fingerprint.md` |
| **Gate** | A checkable criterion a version must pass to be released | `roadmap.md` (RDM-3) |
| **Implementer** | The agent session that implements one issue | `engineering/development-workflow.md` |
| **Issuer** | An identity provider whose access tokens Accipiter accepts | `behavior/identity/token-validation.md` |
| **Job** | Work that outlives its request: background query, export, pages, check and estimate, warm | `behavior/jobs/` |
| **Lane** | One of six separate queues with their own worker processes: `emergency`, `screen`, `external`, `agents`, `background`, `warm` | `behavior/limits/lanes-and-fairness.md` |
| **Live table** | A table with no versions: it is read as it is now, never cached and never repeated | `executors/duckdb.md` (EXD-4.9) |
| **Maintainer** | The human who approves the specification, merges, tags and releases | `engineering/development-workflow.md` |
| **Manifest** | The document Mergus publishes that states which tables exist, where, and at which version | `behavior/session/publications.md` |
| **Model** | A Menura semantic model, registered as an immutable copy identified by its `model_hash` | `behavior/admin/models.md` |
| **Pin** | To fix the exact version of the data a request reads; also the instruction in the manifest that says how | `executors/duckdb.md` (EXD-4.4, EXD-4.11) |
| **Publication** | One manifest of Mergus, identified by its `manifest_id` | `behavior/session/publications.md` |
| **Receipt** | The signed document that states where a result comes from, in three levels: user, auditor, operator | `behavior/receipt/` |
| **Rehearsal** | Running a model that is not active to compare it with the active one; it returns no values | `behavior/admin/models.md` |
| **Repeat** | Running again a request of the audit log, on the same data, to compare fingerprints; it returns no rows | `behavior/admin/repeat.md` |
| **Replica** | One running copy of Accipiter. Replicas share nothing but the object storage | `architecture/deployment.md` |
| **Request** | One call to Accipiter through any door | `behavior/request-path.md` |
| **Scope** | A service permission carried by the access token (`accipiter:query`, …) | `behavior/identity/scopes-and-claims.md` |
| **Seal** | A signed statement of the state of an audit chain, stored apart from it | `behavior/audit/chain-and-seals.md` |
| **Session ticket** | The signed, self-contained document that pins model, publication, reference time and time zone for a session | `behavior/session/tickets.md` |
| **Specification author** | The agent session that writes the specification, creates issues and reviews pull requests | `engineering/development-workflow.md` |
| **Tier** | One of the two levels of the cache: memory and object storage | `behavior/cache.md` |
| **Warm** | To compute results in advance so that later requests are served from the cache | `behavior/jobs/warm.md` |
| **Worker process** | A separate process that runs one DuckDB query at a time | `executors/duckdb-workers.md` |

## Rule keywords

MUST, MUST NOT, SHOULD and MAY have the meaning of RFC 2119 and RFC 8174, and only when written
in capitals (CNV-1).
