# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2026-12-24, for the release of 0.7.0.

## Released

0.7.0, Discover: #465 to #467 and #511. Check first that the release `v0.7.0` has every file, its
image and a green `release` run; if anything is missing, that comes before 0.8.0.

## 0.8.0, the cache: specified and built, never started again

Its four issues are implemented, each on a branch of its own session. **Create no session for them.**
One pull request at a time, in this order, each one bringing `main` first (RDM-8.4: after the tag):

| Order | Issue | Branch | Session |
|---|---|---|---|
| 1 | Specification, label `spec` | `spec/cache-0-8` (this one) | none |
| 2 | #492, the cache of a replica | `issue-492-result-cache`, one commit | `session_01MFyANPmrSBmzo4fyfuCxYh` |
| 3 | #493, the shared cache | `issue-493-shared-tier` | `session_01MFyANQmKD8uEfLuQTdhmx7` |
| 4 | #494, withdrawals and purges | `issue-494-cache-forget` | `session_01MFyANQ4WHXnb4BVNrYRoSg` |
| 5 | #504, plain HTTP on one computer | `issue-504-plain-http-one-computer` | `session_01MFyANSmoY4VuuSJFhYB6ga` |

#493 and #494 hold two old merge commits without a trailer: their pull requests come from a new
branch with one commit (`.claude/lessons.md`). The last one also carries version 0.8.0 and the
release sheet with `loopback_http` (#504). Then: notes, reading #348 whole, tag.

## 0.9.0, the lanes: specified on `spec/lanes-0-9`

Decision 0128, reviewed. #513 and #514 share no file and go at once; then #515 and #516 at once.
They have no session yet: create them after the tag `v0.8.0`, and check their Files again then.

## Promises to other modules

- `ornis` (#348): 0.8.0 `loopback_http` and `scopes_in_both_claims`; 0.9.0 C6 1.2 with
  `machine_clients`, `agent_clients` and `outside_place`, once a release of its check knows it;
  0.12.0 `apply_aliases` and `undo_aliases`.
- Nucifraga (#501, #505): each request is in the roadmap with its version. When planning 0.12.0,
  say to the maintainer whether to split it.

## Neighbors, read 2026-12-24

Menura v1.6.2; Mergus v0.8.0; `ornis-delivery` 0.2.2. Board: `eribertocz/ornis#28`.

## Open items

- For the next issue that has the file: a HUGEINT of 39 digits ends in `ACC_EXD_ENGINE_ERROR`;
  `scripts/ci/find_compatibility_results.py` has no caller; `scripts/release/build.py` does not
  try `cargo fetch` again; `scripts/release/platforms.py` names C6 1.0 in a comment.
- Asked to Menura: the element that each output column references; a bound for `ambiguous_paths`; a
  visited set in `dependencies`.

## Maintainer's decisions since the last hand-over

- Sessions work at the same time only when they share no file; subagents only read (FLU-12.6, FLU-12.13).
- Good requests of other modules are accepted even when they go beyond what Accipiter does today.
- A link to a pull request is given only when it can be merged at that moment.
