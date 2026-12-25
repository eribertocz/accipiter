# 0130 — Access by group, a joint change of model and data, and unpublished data

**Decided by:** Maintainer (scope, FLU-11.3), on the recommendation of the specification author, after a proposal of the platform. **Date:** 2026-12-25. **Status:** accepted.

## Context

The platform proposed that Ceyx writes a row policy of Menura for each group of the company, that
authors and reviewers see data that Mergus has not published yet, and asked whether a renamed
column can stop the new data and the new model at once.

- **Access by group works already.** The roles of the token reach the model (IDN-7.1), and the
  policies of several roles of one person add up (Menura, E4-6.2). What a client that writes
  policies lacks: it cannot read the content of the active model, and two administrators who start
  from the same version overwrite each other, because ADM-3.5 only tells activations at the same
  instant apart.
- **The block is real.** The active model is validated against the new publication (SES-6.2), and a
  model is registered and activated only against the adopted one (ADM-3.1, ADM-3.4). When the
  active model reads a column that was renamed, neither can go first. Accipiter goes on serving the
  previous publication (SES-6.4), but the data stops advancing.
- **A session reads one environment** (SES-1.5), that of `mergus.environment`.

## Decision

- **0.12.0, access by group:** the content of a registered model can be read by whoever administers
  models; an activation may name the version it expects to replace, and is refused when another is
  active; one action activates a version and withdraws the one it replaces (SES-6.9). ADM-3.6
  stays: activating alone does not affect open sessions.
- **0.12.0, joint change:** a model can be registered, proposed and approved against the publication
  that waits because the active model does not fit it, and both are then adopted in one step that
  every replica sees whole. A request never meets the new model with the previous data, nor the
  other way round.
- **After 1.0.0, unpublished data:** a session over a draft that Mergus writes, for its author and
  its reviewers. Its conditions: who may enter is decided by Accipiter from the validated token
  (IDN-7.2), and a file of Mergus may name the author but never grants access; whoever may not
  enter receives the answer of something nonexistent (ERR-1.7); a draft never shows a row or a
  field that the person does not see today; it uses no cache, because the key of Menura is not
  altered (CCH-1.3); its receipt says that it is a draft inside what is signed, and its audit
  records say so too; no export, alarm or usage count comes from it. Publishing stays in Mergus.

The rules of 0.12.0 are written when that version is specified. No rule changes now.

## Alternatives rejected

- **Adopting data that the active model does not fit:** every request over what changed would fail.
- **Making an activation close every open session:** ADM-3.6 exists so that a change of a model does
  not change the figures of somebody who is working. Withdrawing the version is the explicit way.
- **Mergus says who may see a draft:** a second source of permissions, outside the token.

## Consequences

- RDM-2 (0.12.0), RDM-5 and RDM-7 gain their rows.
- Until 0.12.0, a column is renamed in three steps: it is published with both names, the new model
  is activated, and the old name is removed.
- Until drafts exist, a second installation that reads another environment of Mergus serves
  reviewers only.
