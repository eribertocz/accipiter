# Contracts

## Purpose

What a contract is, which contracts Accipiter owns and which it consumes.

## Depends on

[`../doors/api/endpoints.md`](../doors/api/endpoints.md) (API-8.3), [`../roadmap.md`](../roadmap.md) (RDM-5.2).

## CON-1 Contracts

- **CON-1.1.** A contract is a document with a fixed form, carrying the fields `contract` and `contract_version` (semantic version). Each contract has a JSON Schema under [`schemas/`](schemas/) and at least one valid example under [`examples/`](examples/), published with every release (API-8.3).
- **CON-1.2.** Contracts owned by Accipiter:

| Contract | What it is | File |
|---|---|---|
| `accipiter.request` | Request | [`request.md`](request.md) |
| `accipiter.result` | Result in `json` format | [`result.md`](result.md) |
| `accipiter.error` | Error | [`error.md`](error.md) |
| `accipiter.receipt` | Receipt | [`receipt.md`](receipt.md) |
| `accipiter.session` | Description of a session | [`session.md`](session.md) |
| `accipiter.catalog` | Catalog | [`catalog.md`](catalog.md) |
| `accipiter.capabilities` | Capabilities | [`capabilities.md`](capabilities.md) |
| `accipiter.audit_record` | Audit record | [`audit-record.md`](audit-record.md) |
| `accipiter.audit_seal` | Seal | [`audit-seal.md`](audit-seal.md) |
| `accipiter.job` | State of a job | [`job.md`](job.md) |

  Accipiter also owns two signed tokens that are not contract documents and carry no `contract` member, each identified by its `typ`: the session ticket (`accipiter-session+jwt`), whose exact form is in [`session-ticket.md`](session-ticket.md) (SES-2.10), and the session summary (`accipiter-session-summary+jws`), whose exact form is in [`session-summary.md`](session-summary.md) (RCP-6.8a).

- **CON-1.3.** Contracts Accipiter consumes without changing them: from Menura, the query, the security context, the compiled plan, the model description, the model dependencies, the catalog state and the executor contract; from Mergus, the manifest and the environment pointer. The exact versions are in [`consumed.md`](consumed.md).
- **CON-1.4.** A document with an unknown `contract` or an unsupported `contract_version` is rejected. Within one major version, only optional fields are added.
- **CON-1.5.** Until Accipiter 1.0.0, contracts MAY change between minor versions. An incompatible change carries a new version of the contract, is told to the projects that read it before the release (RDM-9.4), and is listed in the release notes. At 1.0.0 they are frozen.
- **CON-1.6.** **Deprecation (from 1.0.0).** Before 1.0.0 nothing is deprecated: what is replaced is removed in the same version (RDM-9.1). From 1.0.0, what will be removed or replaced is first marked, in a release: `deprecated: true` in the JSON Schema or in the API description, with what replaces it in its `description`, and a line in the release notes. It goes on working until the next major version, and at least one minor version (RDM-9.2). From the first deprecated path of the API, its responses carry the header `Deprecation` (RFC 9745) with the date of the release that marked it, and `Sunset` (RFC 8594) once the date of its removal is known. The `openapi` and `contracts` checks then fail when a released element disappears without the mark in the release before.
