# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2026-12-20, during 0.5.0.

## Released

0.4.0, tag `v0.4.0`, 2026-12-18.

## Next version: 0.5.0, the full audit log

Implementation 2026-12-20 to 2026-12-22, freeze and tag 2026-12-23 (earlier if every gate passes).
Issues in order: #385 (PR #399, record content and masking), #369 (PR #382, local directories),
#371 (reading, verification, expiry), all merged; the last issue is the Menura 1.6.0 upgrade with
`asked.filters` (#396, decision 0117). After the tag of 0.5.0:
0.6.0 (full receipt, 2026-12-28) must be left specified, with its issues by area (FLU-14.1).

## Neighbors, read 2026-12-20

Menura v1.6.2 (tagged 2026-12-21, commit `04a91693`; 1.6.0 of 2026-12-20 added `filter_terms`, 1.6.1 and 1.6.2 only fix its release packaging and signing); Mergus v0.7.0; Ornis has no tag.
Dependency board: https://github.com/eribertocz/ornis/issues/28.
Status of the needs of RDM-5 (moved out of the roadmap, #288): published, except the delivery
contract C6 1.0 of `ornis` (promised 2026-12-26, board row 2), the example manifest
with a `live` table of engine `duckdb` (requested from Mergus), and versioned ClickHouse tables
(Mergus phase 1.5) and parameters in the SQL form (Menura 1.6.0), both after the MVP.
For 0.6.0 both neighbors are released (checked 2026-12-21, Menura v1.6.2); C6 1.0 moves to 0.6.0;
menura#863 is delivered in Menura 1.6.0 (`filter_terms`, PLN-9).

## Open items

- #404 is red on `openapi` by design: the routes change in #371. Merge #404, then #371.
- #383 (TST-2.4a fixtures) is an open spec defect; #396 is decided (0117) and implemented with the
  Menura 1.6.0 upgrade.
- #354 / PR #356 is paused; #269, #271, #272, #277 carry the label 0.5.0 and need a check against
  what merged (#379 quality gates).

## Requests to other modules

- menura#863: delivered in Menura 1.6.0 as `filter_terms` (PLN-9).
- Ornis #348: answered through 0.5.0 (trust bundle, seals outside the computer, local storage).

## Maintainer's decisions since the last hand-over

- 0.5.0 ends on 2026-12-23; a version lasts five days from 0.6.0 (RDM-8.12).
- Never cut a version's scope to meet a date.
- Issues are medium or large, by area: the first rule of `AGENTS.md`.
- The version hand-over of the platform (FLU-14), 2026-12-20.

## Decisions pending

- None.

## Points to verify

- Whether Ornis published C6 1.0 and its check (step 14 of the 0.5.0 plan moves to 0.6.0 if not).
- That every 0.5.0 rule has a merged test before the tag (`check_rule_coverage.py`).
