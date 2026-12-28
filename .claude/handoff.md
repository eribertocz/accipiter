# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2026-12-27, for the release of 0.9.0.

## Released

0.9.0, lanes and fairness, on commit `0088e4e9`. Checked after the release: 36 files, the list of
sums, the 11 signatures and the digest of the image. `ornis` knows (#348).

## 0.10.0, the MCP door: specified, in work

Specification on `main` (decision 0132). Each issue in a session of its own, in this order:

| When | Issue | Area |
|---|---|---|
| Started 2026-12-27 | #550 | The code that the API door and the MCP door share |
| After #550, both at once | #551, #552 | Personal data in the catalog; the MCP door up to the tools |
| After #552, both at once | #555, #568 | The scheduled checks; one form before 1.0.0 (decision 0134) |
| After #551, #552, #555 and #568 | #553 | The tools of the MCP door |
| After #553 | #561 | Menura 1.8.0, or 1.9.0 if it is published by then |
| Last | #554 | The checks, the delivery and version 0.10.0 |

- **Before #551:** publish the schema 1.1.0 of `accipiter.catalog` in a specification pull request,
  once #550 has listed it in `contracts-ahead.json`.
- **Before #561:** read the last release of Menura, update the issue, RDM-5 and the pin of TEC-2.
- Before creating a session, check again that its Files exist and are not those of another at work.
  The prompt is only "Implement issue #N of eribertocz/accipiter. Follow AGENTS.md."

## Promises to other modules

- `ornis` (#348): 0.10.0 C6 1.2 with `machine_clients`, `agent_clients` and `outside_place`, only once
  a release of `ornis-delivery` knows it, and `storage.seals_copy.url` as an absolute path; 0.12.0
  `apply_aliases` and `undo_aliases`.
- Nucifraga (#501, #505): each request is in the roadmap with its version. Whether a metric adds
  waits for Menura 1.9.0 (menura#1008). When planning 0.12.0, say to the maintainer whether to split it.

## Neighbors, read 2026-12-28

Menura v1.8.0 (0.9.0 uses 1.7.0; 1.9.0 is planned for 2026-12-31); Mergus v0.9.1; `ornis-delivery`
0.2.3, which only adds Nucifraga: the pin stays at 0.2.2. Board: `eribertocz/ornis#28`.

## Maintainer's decisions since the last hand-over

- 0.9.0 reads Mergus 0.9.1 (0129); access by group and the permissions document of Menura come after
  the MVP (0130, 0131); the signed summaries of the audit log entered 0.9.0 (0133).
- A pinned sum comes from a signed list, or carries a written exception (CIN-1.14, #554).
