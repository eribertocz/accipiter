# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2026-12-25, for the release of 0.8.0.

## Released

0.8.0, the cache and plain HTTP on one computer: #492, #493, #494 and #504, on commit `8d086032`.
Check first that the release `v0.8.0` has its 36 files, its image and a green `release` run; if
anything is missing, that comes before 0.9.0.

## 0.9.0, the lanes: specified, never started again

Specification: branch `spec/lanes-0-9`, decision 0128, reviewed; its pull request goes first. Five
issues, each in a session of its own, created once that pull request is on `main`:

| When | Issue | Area |
|---|---|---|
| At once | #513 | The lanes, their turns and the sources |
| At once | #514 | Slow clients and overload |
| At once | #522 | Menura 1.7.0, and a release that survives a cut of the network |
| After #513 and #522 | #515 | The limits of each user |
| After #513, #514 and #522 | #516 | The status, the load test, the injected failures and version 0.9.0 |

Once #522 is on `main`, and before #515 starts, a small specification pull request takes the schema
and the example of `accipiter.capabilities` to 1.1.0, with `usage` (LIM-11.1).

Before creating a session, check again that its Files exist and are not those of another at work. The
prompt is only "Implement issue #N of eribertocz/accipiter. Follow AGENTS.md."

## Promises to other modules

- `ornis` (#348): 0.9.0 C6 1.2 with `machine_clients`, `agent_clients` and `outside_place`, only
  once a release of `ornis-delivery` knows it; 0.12.0 `apply_aliases` and `undo_aliases`.
- Nucifraga (#501, #505): each request is in the roadmap with its version. When planning 0.12.0,
  say to the maintainer whether to split it.

## Neighbors, read 2026-12-25

Menura v1.7.0 (0.8.0 uses 1.6.2; its 1.8.0 is in work and brings what #501 asks for 0.10.0); Mergus
v0.8.0; `ornis-delivery` 0.2.2. Board: `eribertocz/ornis#28`.

## Open items

- For the next issue that has the file: a HUGEINT of 39 digits ends in `ACC_EXD_ENGINE_ERROR`
  (executor, #513); the first comment of `crates/accipiter-contracts/src/codes.rs` names 0.7.0 (#515).
- Asked to Menura: the element that each output column references; a bound for `ambiguous_paths`; a
  visited set in `dependencies`.

## Maintainer's decisions since the last hand-over

- 0.8.0 goes out with Menura 1.6.2, and 1.7.0 enters in 0.9.0 (decision 0089).
