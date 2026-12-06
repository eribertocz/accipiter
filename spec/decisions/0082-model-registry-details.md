# 0082 — Details of the model registry

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

Implementing #155 showed that ADM-3.1 to ADM-3.5 left results, codes and their order open (#156):
the catalog schema registration validates against, two contents with one `model_hash`, the
meaning of `previous`, activating the active version, the scope of clearing proposals, the order
of the activation checks, the loser of two concurrent activations, and the form of the identities
of an entry.

## Decision

The recommendations of #156 (ADM-3.1, ADM-3.2, ADM-3.3, ADM-3.4, ADM-3.5):

- Registration validates against the catalog schema of the adopted publication; without one,
  `ACC_REC_NO_DATA_PUBLICATION`. The version is the `model_hash` against that schema.
- Two contents with one `model_hash`: the first copy is kept; the second answers as already
  registered.
- `previous` is a version that was active and is not now.
- Activating the active version changes nothing and answers 200 with its entry.
- A new proposal clears the earlier approval; activating a version clears the proposals and
  approvals of every other version.
- Order of codes: `ACC_ADM_MODEL_NOT_FOUND`, `ACC_REC_NO_DATA_PUBLICATION`,
  `ACC_ADM_MODEL_INCOMPATIBLE`, `ACC_ADM_MODEL_NOT_PROPOSED`, `ACC_ADM_SECOND_APPROVER_REQUIRED`.
- A new code `ACC_ADM_MODEL_ACTIVATION_CONFLICT` (`conflict`) for the loser of two concurrent
  activations or of two concurrent changes of one entry.
- `proposed_by`, `approved_by` and `activated_by` are Menura subjects, like `registered_by`.

## Consequences

Implemented in #155. Its "Files" also gain `crates/accipiter-program/tests/` and `justfile`, for
the test against the real S3-compatible server.
