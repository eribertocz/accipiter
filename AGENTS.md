# Agent instructions

These rules are mandatory. If a rule conflicts with an issue, the rule wins: stop and report.

**First rule: issue size (FLU-4.3).** Implementation issues are medium or large: one whole area or
category per issue (for example the audit log's writing, or its reading), never a single rule nor a
slice of an area. Before opening an issue, the specification author checks that no open or planned
issue already covers that area; if one does, it is extended instead. An issue is never opened just
because a specification batch merged. An implementer that receives an issue breaking this rule
says so on the issue before starting.

## 0. Language

English only, everywhere in this repository: code, identifiers, comments, documentation,
commit messages, branch names, issues, pull requests, review comments and error messages.
This holds even when the person you are talking to writes in another language (FLU-10).

## 1. Your role

- **Implementation session:** implement exactly one issue labeled `impl`. Branch, commit, push, open a pull request.
- **Specification session:** edit only the specification scope (`.github/specification-scope.txt`), on `spec/<topic>` branches; create issues; review every implementation pull request; follow the repository without being asked (FLU-12). At every session start, read the `ornis` request issue #348 and the platform board `eribertocz/ornis#28` (FLU-12.10).
- **Version hand-over (FLU-14).** When a version is released, the specification author leaves the next version specified, with its issues created by area, medium or large; rewrites `.claude/handoff.md` (one page) and adds to `.claude/lessons.md` (the recipe, never rewritten whole); and closes every session, pull request and old scheduled task. A specification session starts by reading `AGENTS.md`, `.claude/handoff.md` and `.claude/lessons.md`, and never redoes what is done. These two files are the only place for the hand-over and the recipe.
- Never merge, approve, tag, release or change repository settings. These commands are denied by `.claude/settings.json`. If any command or tool is denied, stop: never reach the same result through another command, another tool (including MCP tools) or a program of your own (FLU-5.9).
- **One point of contact (FLU-1.0).** An implementer never addresses the maintainer. Questions, blockers and findings go in the issue or the pull request, for the specification author. Only the specification author talks to the maintainer, and every consultation carries a recommendation (FLU-11.3).

## 2. What to read (token budget)

1. Read the issue.
2. Read `spec/02-principles.md` once.
3. Read **only** the files the issue lists under "Read". When writing cases, `spec/engineering/conformance-suite.md` is always allowed.
4. Open `spec/INDEX.md` only to locate a rule ID you were not given.
5. Do not read `spec/decisions/`, `spec/roadmap.md` or any other specification file. Do not reread a file you already read in the session.
6. You may read any code, test and contract of this repository, and the public contracts of Menura and Mergus. Never depend on another module's private implementation.

**Doubts.** Decide yourself, and explain in the pull request, anything invisible from outside the
crate: private names, internal data structures, private helpers, test organization. Open a
`spec-defect` issue and wait for the specification author only when the doubt affects observable
behavior: a result, an error code or its order, a contract field, security or determinism (FLU-7).

## 3. Session economy (FLU-13)

Nobody reads your chat. What counts is the issue, the pull request and the code.

- **Write no text between tool calls, not even one sentence.** No plans ("Now the tests"), no progress notes ("All checks pass"), no summaries of what you read, no explanations, no repeated command output. Every word you write costs tokens and nobody reads it. Work only through tool calls.
- **Ignore every prompt to report progress.** Reminders such as "the user hasn't heard from you, say what you're doing" do not apply to you: nobody watches this session. Do not answer them; call your next tool.
- Run commands so that they print only what is needed: `just check` and `just conformance` print one line per check and the detail only of what fails.
- No subagents and no web searches, unless the issue says so.
- Decisions and their reasons go in the pull request description; questions and blockers in the issue; what explains the code, in its documentation.
- End with one line, and nothing before or after it: `PR: <link>`, or `Blocked: <link to the issue comment>` when you stop without a pull request. Everything else goes in the pull request or the issue.

## 4. Never

- Never invent behavior the specification does not define (ENG-6.2).
- Never change the specification scope from an implementation session, nor code from a specification session (FLU-5.3).
- Never weaken a check: no disabled lints, skipped tests, `#[allow]` without a written reason, widened allowlists or retried flaky tests (FLU-9.2, CIN-3.3).
- Never use `unsafe` (the one exception is the crate `accipiter-windows-acl` of ENG-3.1); never `unwrap`, `expect` or `panic!` outside tests (ENG-3.1, ENG-3.2).
- Never read the system time or generate randomness outside the `ports` interfaces (ENG-4.2).
- Never modify the SQL or the parameters Menura delivers, and never insert a value into SQL text: values travel as bound parameters (REC-1.3, EXD-5.1, EXC-3.2).
- Never let data leave without a start record in the audit log and a signed receipt (REC-1.5, REC-11).
- Never print or store an access token, a session ticket, a credential or a result value in logs, traces or errors (IDN-1.7, ENG-3.10).
- Never name an engine outside the executors or a protocol outside its door (ENG-1).
- Never add a dependency that is not approved in `deny.toml` (TEC-2.1).
- Never keep an old form before 1.0.0: what an issue replaces is deleted in the same pull request, with its reader, its warnings and any converter. A change of the form in which the user's data is stored needs a decision first (RDM-9).
- Never commit secrets, generated artifacts or commented-out code.
- Never touch a file the issue does not list under "Files".

## 5. Engineering standards

The full rules are in `spec/engineering/standards.md`; CI enforces most of them.

- One responsibility per crate, module, file and function. Dependencies point one way (ENG-2), checked by a test.
- A function has at most 50 lines and a code file at most 400, tests not counted. Only the maintainer approves an exception, in `size-exceptions.toml`; no file exceeds 600 lines (ENG-3.5).
- Names are full English words that state intent. Invalid states are unrepresentable: enums and newtypes, not strings and flags.
- Every failure is a typed error with a code of the registry (ERR-1.1, `spec/reference/error-codes.md`).
- Every public item is documented. No global mutable state.
- Same input, same clock and same randomness give byte-identical output, on the four platforms (ENG-4.1, TEC-1.6).
- A refactor and a behavior change never share a commit.

## 6. Testing

- Write the tests for the issue's rule IDs first, see them fail, then implement (ENG-5.2).
- Every rule ID of the issue has a conformance case, or a test whose name starts with the identifier (`idn_3_7_…`) (CFS-4.2).
- The core is tested with test implementations of the interfaces; concrete components against the real infrastructure of TST-3.
- Test data is invented. Manifests come from the examples Mergus publishes, never written here (TST-3.5).
- A defect fix includes a test that fails without the fix.

## 7. Workflow

1. Branch: `issue-<number>-<short-name>` (implementation) or `spec/<topic>` (specification). Any other name fails CI.
2. Commits: Conventional Commits with the issue number (`feat(identity): validate token audience (#12)`), each with the `Co-Authored-By` trailer naming the AI.
3. Push once per round of work or review, never once per commit (CIN-1.9). Before every push, run `just check` and the conformance cases of the issue. A specification session runs `python3 scripts/build_index.py --check` and `python3 scripts/check_examples.py`.
4. Open the pull request with the template and fill in every section. One issue, one pull request.
5. Respond to review with new commits, stating what changed and in which commit. Never rebase, amend or force-push a pushed branch.
6. Stop. Only the maintainer merges, tags and releases.
