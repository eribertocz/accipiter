# Administration: models and rehearsal

## Purpose

How a model enters Accipiter, becomes active, is rolled back or withdrawn, and how a candidate
model is rehearsed against the active one before activating it.

Accipiter does not read the repository of the model or a live folder. An administrator
**registers** a version of the model by stating where it is; Accipiter validates it with Menura
and keeps **its own immutable copy**. From then on that version is identified by the
`model_hash` of Menura and cannot change. Nobody can therefore alter an active model underneath,
and any old query can be repeated with the exact model.

## Depends on

[`configuration.md`](configuration.md) (ADM-1), [`../request-path.md`](../request-path.md) (REC-2.5), [`../session/publications.md`](../session/publications.md) (SES-6.3, SES-6.9), [`../session/tickets.md`](../session/tickets.md) (SES-1.3), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-9.6), [`../audit/records.md`](../audit/records.md) (AUD-2.1a), [`../jobs/warm.md`](../jobs/warm.md).

## ADM-3 Models

- **ADM-3.1.** **Register.** It receives a version of the model, as its content in the request body: `POST /v1/admin/models` with `{"model": <the model document as a string>, "label": <optional string>}`, within the sizes of ADM-3.1a. Accipiter never fetches a model from a location given in a request, so registering opens no path to a file or an address (no SSRF); `accipiter admin models register <file>` reads the local file and sends its content. A body that is not that object is `ACC_ADM_MODEL_REQUEST_INVALID`. Accipiter validates it with `validate` and `load` of Menura against the catalog schema of the adopted publication, obtains its `model_hash` and keeps an immutable copy in the durable store. Without an adopted publication, registering is refused with `ACC_REC_NO_DATA_PUBLICATION`. A model that does not validate is not registered (decision 0082).
- **ADM-3.1a.** **Sizes of a registration (from 0.6.0).** The model is at most 10 MiB **[Default]**, counted in bytes of its UTF-8 form after its JSON string is decoded. For `POST /v1/admin/models` the door reads at most 21 MiB of the body (twice the model limit, for JSON escapes, plus 1 MiB) instead of the limit of REC-2.5; at the first byte past it, it stops reading and answers `ACC_REC_REQUEST_TOO_LARGE` without parsing. A body within that limit whose decoded `model` exceeds 10 MiB also answers `ACC_REC_REQUEST_TOO_LARGE`, and nothing is validated or stored. In 0.3.0 to 0.5.0 the limit counted characters, not bytes.
- **ADM-3.2.** The version of a model is its `model_hash`. Registering the same content twice gives the same version. Two contents that give the same `model_hash` against the same catalog schema are the same version: the first copy is kept, and the second registration answers as already registered (decision 0082). The administrator MAY add a readable label (for example, the version of the repository of the model), which is informative only.
- **ADM-3.3.** **See the models.** `GET /v1/admin/models` answers `{"models": [...]}`, ordered by registration time, newest first; each entry has `version` (the `model_hash`), `label` (or `null`), `registered_at`, `registered_by` (the Menura subject, IDN-7.6), `status`, `proposed_by` and `approved_by` (or `null`) and `activations` (a list of `{activated_at, activated_by, deactivated_at}`). `POST /v1/admin/models` answers 201 with the entry of the version, or 200 with it when the content was already registered (ADM-3.2). It lists the registered versions with: version, label, when and who registered it, status (`registered`, `active`, `previous`, `withdrawn`) and its history of activations. `previous` is a version that was active and is not now. `proposed_by`, `approved_by` and `activated_by` are Menura subjects (IDN-7.6), like `registered_by`; the issuer and the subject are kept apart for the comparison of IDN-2.5 (decision 0082).
- **ADM-3.4.** **Activate.** Conditions, all mandatory: the version is registered and not withdrawn; it is compatible with the current data publication, validated in strict mode (SES-6.3); and, if `models.require_second_approver = true`, it was approved by an identity different from the one that proposed it. Without an adopted publication there is nothing to validate against, so activation is refused with `ACC_REC_NO_DATA_PUBLICATION`. **Propose and approve (0.3.0):** `POST /v1/admin/models/{version}/propose` records who proposes the version for activation, replacing any earlier proposal of it; `POST /v1/admin/models/{version}/approve` records the approval and requires a proposal (otherwise `ACC_ADM_MODEL_NOT_PROPOSED`) and an identity different from the proposer (otherwise `ACC_ADM_SECOND_APPROVER_REQUIRED`). Identities compare by issuer and subject (IDN-2.5). A new proposal of a version clears its earlier approval. Activating a version clears the proposal and the approval of every other version; the activated version keeps its own. Activating the active version changes nothing and answers 200 with its entry. When several conditions fail, the code is the first of: `ACC_ADM_MODEL_NOT_FOUND`, `ACC_REC_NO_DATA_PUBLICATION`, `ACC_ADM_MODEL_INCOMPATIBLE`, `ACC_ADM_MODEL_NOT_PROPOSED` (approve only), `ACC_ADM_SECOND_APPROVER_REQUIRED` (decision 0082). Both answer 200 with the entry of the version (ADM-3.3); `activate` answers 200 with it too. When `require_second_approver = false`, proposing and approving are allowed and not required.
- **ADM-3.5.** Activation is atomic and seen by every replica: a request uses the complete previous model or the complete new one. Replicas learn the active model by reading the durable store, every 5 seconds at most **[Default]**. Of two concurrent activations, or two concurrent changes of one entry, exactly one is applied; the other fails with `ACC_ADM_MODEL_ACTIVATION_CONFLICT` and changes nothing (decision 0082).
- **ADM-3.6.** Activating does not affect open sessions: they keep their pinned model (SES-1.3).
- **ADM-3.7.** **Roll back.** It reactivates the previous active version with a single action. It meets the same conditions of ADM-3.4, except the second approval: rolling back does not require it, so that it is immediate.
- **ADM-3.8.** **Withdraw.** It marks a version as withdrawn (SES-6.9). The active version cannot be withdrawn: another is activated first.
- **ADM-3.9.** Registered versions are kept for at least the retention period of the audit log (AUD-9.6). There is no function to delete a version earlier.
- **ADM-3.10.** If there is no active model, Accipiter starts, serves the administration functions and answers `ACC_REC_NO_ACTIVE_MODEL` to everything else.

## ADM-4 Rehearsal of a model

- **ADM-4.1.** The rehearsal compares a candidate version with the active one, over the current publication, activating nothing.
- **ADM-4.2.** Input: the candidate version and a set of reference queries, each with its permission profile. By default, the warm plan.
- **ADM-4.3.** The report contains: the comparison of definitions of Menura (`diff`); and, for each reference query, one of these outcomes: `same` (same fingerprint), `changed`, `fails_in_candidate` (with the Menura diagnostics) or `fails_in_both`.
- **ADM-4.4.** For a `changed` query, the report states: rows on each side, how many rows differ and, for each metric column, the largest relative difference. **It does not include the values** **[Default: whoever administers need not be authorized to see the business figures; whoever needs the figures runs the query with their own permissions]**.
- **ADM-4.5.** The queries of the rehearsal run in the lane `warm`, are recorded with the purpose `rehearsal` (AUD-2.1a), and their results are not stored in the cache.
- **ADM-4.6.** The rehearsal is a job: its status is read and its report is collected. The report expires like a job result.

## Fields, configuration and codes

```toml
[models]
require_second_approver = false       # ADM-3.4
```

| Code | Rule | Class |
|---|---|---|
| `ACC_ADM_MODEL_INVALID` | ADM-3.1 | `invalid_request` (with Menura diagnostics) |
| `ACC_ADM_MODEL_REQUEST_INVALID` | ADM-3.1 | `invalid_request` |
| `ACC_ADM_MODEL_NOT_PROPOSED` | ADM-3.4 | `conflict` |
| `ACC_ADM_MODEL_NOT_FOUND` | ADM-3 | `not_found` |
| `ACC_ADM_MODEL_INCOMPATIBLE` | ADM-3.4 | `conflict` |
| `ACC_ADM_SECOND_APPROVER_REQUIRED` | ADM-3.4 | `conflict` |
| `ACC_ADM_MODEL_ACTIVATION_CONFLICT` | ADM-3.5 | `conflict` |
| `ACC_ADM_MODEL_ACTIVE` | ADM-3.8 | `conflict` |
| `ACC_ADM_NO_PREVIOUS_MODEL` | ADM-3.7 | `conflict` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Registering an invalid model | `ACC_ADM_MODEL_INVALID` with diagnostics; not stored | ADM-3.1 |
| 2 | The original file is changed after registering | The registered model does not change | ADM-3.1 |
| 3 | Registering the same content twice | Same version | ADM-3.2 |
| 4 | Activating a model that requires a column the publication does not have | `ACC_ADM_MODEL_INCOMPATIBLE` | ADM-3.4 |
| 5 | Activating with the second approval required, the same person proposes and approves | `ACC_ADM_SECOND_APPROVER_REQUIRED` | ADM-3.4 |
| 6 | Requests during an activation, on two replicas | Each uses one complete model; after 5 s all use the new one | ADM-3.5 |
| 7 | A session opened before activating | Keeps its model | ADM-3.6 |
| 8 | Rolling back | A single action; the previous one active | ADM-3.7 |
| 9 | Withdrawing the active version | `ACC_ADM_MODEL_ACTIVE` | ADM-3.8 |
| 10 | Rehearsal of a candidate that changes a metric | `changed`, with rows and relative difference, without values | ADM-4.4 |
| 11 | Rehearsal of a candidate that removes a field in use | `fails_in_candidate` with the diagnostic | ADM-4.3 |
| 12 | After a rehearsal | The active model did not change; nothing new in the cache | ADM-4.1, ADM-4.5 |
| 13 | Start-up with no active model | Starts; serves only administration | ADM-3.10 |
| 14 | A registration whose decoded model is 5 Mi + 1 characters of two UTF-8 bytes each (10 MiB + 2 bytes, fewer than 10 Mi characters) | `ACC_REC_REQUEST_TOO_LARGE`; nothing stored | ADM-3.1a |
| 15 | A registration whose decoded model is exactly 10 MiB, in a body of 20 MiB because of its escapes | Not refused for its size: the model is validated | ADM-3.1a |
| 16 | A body of 22 MiB sent to `POST /v1/admin/models` | `ACC_REC_REQUEST_TOO_LARGE`; the door read no more than 21 MiB of it | ADM-3.1a |
