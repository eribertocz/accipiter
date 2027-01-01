---
name: add-conformance-case
description: Add a conformance case in the exact format of spec/engineering/conformance-suite.md. Use when a rule needs a test case.
---

# Add a conformance case

1. Read `spec/engineering/conformance-suite.md` (CFS-2 and CFS-3) if you have not read it in this session.
2. Find the row of the "Test cases" table the case implements, in the file the issue lists.
3. Create `conformance/cases/<area>/<id>.toml`: `<area>` is the rule prefix in lower case (CFS-2.1); `<id>` is `<area>-<short-name>-<nnn>`.
4. Fill in `id`, `rules` (every rule the case covers), `since` (the version of the issue), `config`, `model`, `data`, `clock`, `doors` and `steps`.
5. Use only fixtures under `conformance/fixtures/`. Never write a manifest by hand: copy it from the examples Mergus publishes (CFS-2.2). Data is invented (TST-1.5).
6. State what is observable from outside: status or exact error code, rows, fingerprint, audit records, and `expect.absent` for anything that must not leak (CFS-3.3 to CFS-3.7).
7. A silence case uses two steps and `expect.identical_to` (CFS-3.9). A parity case uses `doors: all` (CFS-3.8).
8. Run `just conformance <id>` and confirm it fails before the implementation exists.
9. An expected document is written by the pull request that adds the case; an existing one changes only as CFS-5.1 says.
