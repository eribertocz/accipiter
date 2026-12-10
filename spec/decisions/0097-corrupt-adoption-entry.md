# 0097 — A corrupt entry of the adoption list

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-10. **Status:** accepted.

## Context

SES-6.6 said what happens when an object of the adoption list can be neither written nor read, but
not when it exists and its content is not a valid entry. The review of pull request 204 accepted
the implemented behavior and recorded that the rule would say it.

## Decision

A corrupt object is never rewritten or skipped. An adoption that meets it fails (SES-6.4). A lookup
that meets it, by `manifest_id` or while listing by instant, fails with
`ACC_OPS_STORAGE_UNAVAILABLE`, as when the durable place cannot be read. Skipping it would make the
answer of a lookup by instant depend on which objects happened to be readable, and replicas could
disagree (SES-4.1).

## Rules affected

SES-6.6.
