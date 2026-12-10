# 0099 — Describe, news and opening in the past when a store is gone or unreachable

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-10. **Status:** accepted.

## Context

Issue 217, found while implementing issue 215, raised three gaps:

- `accipiter.session` requires `expiry_shortened` in every description, but describe could not know it: the ticket did not hold it.
- SES-4.2 did not say what opening in the past answers when the adoption list or the Mergus catalog cannot be reached, or when the manifest of an entry does not exist.
- SES-5.1 and SES-5.2 did not say what describe and news answer when what the ticket pinned is gone or cannot be reached.

## Decision

- The ticket carries a new claim, `short`: whether its expiry was shortened when it was issued. Describe answers it as `expiry_shortened`. Answering `false` on describe would state something Accipiter does not know. Making the field optional in `accipiter.session` would need a new version of that contract, and so a code change in the same pull request as the specification. The ticket format has no released version yet: no released Accipiter has issued a ticket, so the new required claim breaks nothing (CON-1.5).
- Opening in the past and describe use the codes of SES-7.4, keeping the store apart.
  - A store that says the object does not exist answers `ACC_SES_PUBLICATION_NOT_AVAILABLE` when opening in the past, and `ACC_SES_PINNED_STATE_GONE` on describe.
  - A store that cannot be reached answers its own code: `ACC_OPS_STORAGE_UNAVAILABLE` for the durable place and `ACC_SES_UNAVAILABLE` for the Mergus catalog. The client can then try again.
  - Merging both unreachable cases into `ACC_SES_UNAVAILABLE` was rejected, because SES-7.4 and SES-6.6 already tell them apart.
- News answers `usable = false` when what was pinned is gone, as SES-5.2 already said. It fails with the code of the store when a store cannot be reached.

## Rules affected

SES-2.2, SES-4.2, SES-5.1, SES-5.2; `contracts/session-ticket.md`.
