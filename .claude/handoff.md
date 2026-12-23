# Hand-over (FLU-14.2)

Rewritten whole at every release; at most one page. Written 2026-12-23, after 0.6.1.

## Released

0.6.1, tag `v0.6.1`, 2026-12-23: the content of 0.6.0. `v0.6.0` has no files (#502).

## Next version: 0.7.0, Discover

Specified in #464. Order: #489 (#470, the base), then #464, then the pull requests of #465
(catalog), #466 (values, freshness, capabilities, explain) and #467 (search), whose branches are
built and reviewed; each one brings in `main` first. Then a release issue: version, release sheet,
guides. The three branches overlap: one opens at a time.

## 0.8.0, the cache: specified on `spec/cache-0-8`

#492, #493 and #494 are built on their branches. Nothing of it merges before the tag `v0.7.0`.

## Neighbors, read 2026-12-23

Menura v1.6.2; Mergus v0.8.0 (its `main` still writes manifest contract 1.4.0); ornis v0.2.1, C6
1.0. C6 1.1 is defined; declare it only when ornis says on #348 which delivery check knows it.

## Open items

- `loopback_http` of C6 1.1 (#348): specify it and say its version there.
- #348, 2026-12-23, without a date: `scope_claim` as the ceiling of the person (IDN-6.2).
- #501 (Nucifraga): personal mark of a field, additive metric, higher is better. Needs a version.
- A HUGEINT of 39 digits ends in `ACC_EXD_ENGINE_ERROR`; `scripts/ci/find_compatibility_results.py`
  has no caller; `scripts/release/build.py` does not try `cargo fetch` again. Put them in the next
  issue that has those files.

## Requests to other modules

- Menura: the element that each output column references; a bound for `ambiguous_paths`; a visited
  set in `dependencies`, which is exponential on dense graphs with a row policy.
- Mergus: `pin_sources` creates the view as one identifier (MG-0210); given to the maintainer.

## Maintainer's decisions since the last hand-over

- Mergus 0.8.0 data in 0.6.0; `unicode-normalization` for the search of 0.7.0.
- A total review before 1.0.0 (decision 0121).

## Decisions pending

- The versions of `loopback_http` and of #501.
