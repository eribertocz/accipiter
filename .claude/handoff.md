# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2027-01-01, for the release of 0.10.0.

## Released

0.10.0, the MCP door, tag `v0.10.0` on commit `bdb15028`, 2027-01-01. The specification author checks the
files, the signed list and the image after the release run 53137028101, and says it to `ornis` (#348).

## 0.11.0, the jobs: specified

Needs Menura 1.8.0, released; needs Mergus 0.9.1, released. Decisions 0140 and 0141. In this order, each
issue in a session of its own:

| When | Issue | Area |
|---|---|---|
| First, both at once | #594, #595 | The store of jobs, the queue and the background query; the runner of the suite |
| After #595 and the schemas | #596 | The fingerprint `acc-fp2` (#586) |
| After #594 and #596 | #597 | Exports, pages and batches |
| After #597 | #598 | Check and estimate; warming |
| After #598 | #599 | The tools of the MCP door for the jobs, and `result_ref` |
| Last | #600 | The checks, the delivery and version 0.11.0 |

- **After #595 and before #596:** publish, in a specification pull request, `accipiter.receipt` 1.1.0 and the
  session summary without the pattern `^acc-fp1:`, and `accipiter.capabilities` 1.2.0 with `jobs`.
  `contracts-ahead.json` must list them first.
- **Before starting #596 beside #594:** compare the files that #594 already changed with those of #596.
- Before #600: if Menura 1.9.0 (#501), Mergus 0.10 (#581) or an `ornis-delivery` that knows C6 1.2 (#348) is
  published, each gets its issue, or its place in the roadmap is moved and said.
- The prompt of a session is only "Implement issue #N of eribertocz/accipiter. Follow AGENTS.md."

## Promises to other modules

- Ceyx (#586): the construction of `acc-fp2` and its vectors, said there before the release.
- Mergus (#581), when 0.10 is published: reading `published/`, a schema before the first dot of `physical`, a
  row of the threat model for `raw` in the same store, and a test of SQLite in WAL mode on the four platforms.
- `ornis` (#348): C6 1.2 once `ornis-delivery` knows it; 0.12.0 `apply_aliases` and `undo_aliases`.
- Nucifraga (#501, #505): each request is in the roadmap. Whether a metric adds waits for Menura 1.9.0. When
  planning 0.12.0, say to the maintainer whether to split it.

## Neighbors, read 2027-01-01

Menura v1.8.0 (1.9.0 was planned for 2026-12-31 and is not published); Mergus v0.9.1; `ornis` v0.2.3.
Board: `eribertocz/ornis#28`, no answer since the last one.

## Maintainer's decisions since the last hand-over

- Before 1.0.0 there is no backward compatibility (0134). PostgreSQL catalogs come after 1.0.0 (0136).
- The fingerprint of 0.11.0 replaces the earlier one (#586).
