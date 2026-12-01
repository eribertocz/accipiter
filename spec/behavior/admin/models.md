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

[`configuration.md`](configuration.md) (ADM-1), [`../session/publications.md`](../session/publications.md) (SES-6.3, SES-6.9), [`../session/tickets.md`](../session/tickets.md) (SES-1.3), [`../audit/reading-and-expiry.md`](../audit/reading-and-expiry.md) (AUD-9.6), [`../audit/records.md`](../audit/records.md) (AUD-2.1a), [`../jobs/warm.md`](../jobs/warm.md).

## ADM-3 Models

- **ADM-3.1.** **Register.** It receives the location of a version of the model. Accipiter reads it, validates it with `validate` and `load` of Menura, obtains its `model_hash` and keeps an immutable copy in the durable store. A model that does not validate is not registered.
- **ADM-3.2.** The version of a model is its `model_hash`. Registering the same content twice gives the same version. The administrator MAY add a readable label (for example, the version of the repository of the model), which is informative only.
- **ADM-3.3.** **See the models.** It lists the registered versions with: version, label, when and who registered it, status (`registered`, `active`, `previous`, `withdrawn`) and its history of activations.
- **ADM-3.4.** **Activate.** Conditions, all mandatory: the version is registered and not withdrawn; it is compatible with the current data publication, validated in strict mode (SES-6.3); and, if `models.require_second_approver = true`, it was approved by an identity different from the one that proposed it. Without an adopted publication there is nothing to validate against, so activation is refused with `ACC_REC_NO_DATA_PUBLICATION`.
- **ADM-3.5.** Activation is atomic and seen by every replica: a request uses the complete previous model or the complete new one. Replicas learn the active model by reading the durable store, every 5 seconds at most **[Default]**.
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
| `ACC_ADM_MODEL_NOT_FOUND` | ADM-3 | `not_found` |
| `ACC_ADM_MODEL_INCOMPATIBLE` | ADM-3.4 | `conflict` |
| `ACC_ADM_SECOND_APPROVER_REQUIRED` | ADM-3.4 | `conflict` |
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
