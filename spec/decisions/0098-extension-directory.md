# 0098 — A private extension directory per process

**Decided by:** Specification author (technical decision, FLU-11.1), on spec-defect 213. **Date:** 2026-12-10. **Status:** accepted. Amends decision 0096.

## Context

EXD-2.4 (decision 0096) had the worker write the signed `ducklake` file to its private temporary
directory and load it from there. EXD-3.5 empties that directory when the process starts and ends.
CI on pull request 212 showed the two cannot both hold on Windows: a loaded extension DLL can be
neither removed nor overwritten while the process lives, and DuckDB never unloads it. Removing it
after `LOAD` fails on Windows; keeping it breaks EXD-3.5 and makes replicas that share
`storage.local_temp` collide.

## Decision

Option 1 of spec-defect 213. A new rule, EXD-3.5a:

- Each process that runs the engine has a private extension directory,
  `<storage.local_temp>/extensions/<process id>/`, checked at start-up like the temporary directory.
- It holds only the extension file. The process that started a worker removes the worker's directory
  after the worker exits. At start-up, directories of processes that no longer run are removed and
  those of live processes are left alone.
- In single-process mode the program's own directory is removed at its next start.
- The temporary directory of EXD-3.5 never holds the extension file, so its rule and test are
  unchanged.

The other options were rejected: amending EXD-3.5 blurs what the temporary directory holds, and
removing the file only where the system allows it makes the platforms behave differently (TEC-1.6).

## Rules affected

EXD-2.4, EXD-3.5a (new).
