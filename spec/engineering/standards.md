# Engineering standards

## Purpose

The rules every line of Accipiter code follows. CI checks those a tool can check; the rest are
checked in the review of each pull request.

## Depends on

[`../architecture/components.md`](../architecture/components.md), [`testing.md`](testing.md), [`performance.md`](performance.md), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.1).

## ENG-3 Code quality

| ID | Rule | Check |
|---|---|---|
| ENG-3.1 | No unsafe code. The one exception is `accipiter-windows-acl`, which only reads the access control list of a path on Windows (TEC-1.7, OPS-4.1, decision 0064): it has `#![deny(unsafe_code)]`, allows it in one module, and every `unsafe` block carries a `// SAFETY:` comment that states why it is sound | `#![forbid(unsafe_code)]` in every other crate; for the exception, `deny`, one allowing module and a comment per block |
| ENG-3.2 | No `unwrap`, `expect` or `panic!` outside tests; every failure is a typed error with a code (ERR-1.1) | `clippy` lints as errors |
| ENG-3.3 | Clean format and lints: `rustfmt`, and `clippy` with `pedantic`, warnings as errors | CI |
| ENG-3.4 | Every public item is documented: what it does, its errors and, where useful, an example | `missing_docs` as error |
| ENG-3.5 | **Size.** A function has at most 50 lines. A code file has at most 400 lines, not counting its tests. Exceeding either fails CI, unless the file or function is listed in `size-exceptions.toml` with its written reason. That file belongs to the maintainer (`CODEOWNERS`): only the maintainer approves an exception. No file exceeds 600 lines, with or without an exception: it is split | `clippy` lint `too_many_lines` as error, and a CI check |
| ENG-3.6 | Names are full English words that state intent; no abbreviations | Review |
| ENG-3.7 | No dead code and no commented-out code | Lints and review |
| ENG-3.8 | Invalid states cannot be represented: enums and newtypes instead of strings and loose flags | Review |
| ENG-3.9 | No global mutable state and no hidden effects | Review |
| ENG-3.10 | A secret, an access token or a result value is never printed: the types that hold them have no debug representation that shows them | Review and test |

## ENG-4 Determinism

- **ENG-4.1.** For the same input, the same clock and the same randomness, Accipiter produces byte-identical output.
- **ENG-4.2.** The clock and randomness are obtained only from `ports`. No crate reads the system time or generates randomness on its own, except the real implementation of those two interfaces.
- **ENG-4.3.** No output depends on the iteration order of an unordered collection. Lists that are delivered have an order defined in this specification.

## ENG-5 Testing

| ID | Rule |
|---|---|
| ENG-5.1 | Every behavioral rule has at least one test with its identifier in the name, and every process rule a CI check or a review item (TST-1.1) |
| ENG-5.2 | The tests of a rule are written before the code and fail first |
| ENG-5.3 | Unit tests live next to the code; conformance tests live in `accipiter-conformance` |
| ENG-5.4 | The core is tested without real infrastructure, with test implementations of the interfaces; concrete components are tested against the real infrastructure of TST-3 |
| ENG-5.5 | Every defect fix adds a test that fails without the fix |
| ENG-5.6 | Property tests, with the crate of TEC-3, generate their inputs and run at least 256 cases each in every CI run; a failing input is kept as a regression case. They state three properties: **determinism** (ENG-4.1): two fresh instances given the same generated requests, clock and randomness give byte-identical responses, receipts and audit records; **isolation** (TST-2.4): the response to a generated request of one permission profile is byte-identical, except `request_id` and instants, whether or not generated requests of another profile ran before it; **fingerprint** (RCP-3.1): a generated result gives the same fingerprint for any order of its rows and any split into batches, and another fingerprint when one value, the name or the type of one column changes |

## ENG-6 Decisions and changes

- **ENG-6.1.** Architectural decisions are recorded as numbered documents in the repository (`spec/decisions/`).
- **ENG-6.2.** A behavior this specification does not define is a specification defect: it is reported and decided; it is never invented in code.
- **ENG-6.3.** A refactor and a behavior change never share a commit.
- **ENG-6.4.** A function is done only when all of its tests pass.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Direct read of the system time outside the clock implementation | The check fails | ENG-4.2 |
| 2 | Debug representation of an access token | Does not show its content | ENG-3.10 |
| 2a | Debug and display representation of every type of `accipiter-ports` and of the program that holds a secret, a session ticket, a key or a result value | Shows none of its content | ENG-3.10 |
| 2b | Two fresh instances given the same 256 generated requests, clock and randomness | Byte-identical responses, receipts and audit records | ENG-4.1, ENG-5.6 |
| 2c | A generated result whose rows are shuffled and split into other batches | Same fingerprint; one value changed gives another | ENG-5.6 |
| 3 | A public item without documentation | Does not compile | ENG-3.4 |
| 4 | A file of 401 lines with no registered exception | CI fails | ENG-3.5 |
| 5 | A file of 601 lines with a registered exception | CI fails | ENG-3.5 |
| 6 | A function of 51 lines with no registered exception | CI fails | ENG-3.5 |
