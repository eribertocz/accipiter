# Development workflow

## Purpose

Who does what, how the agent sessions are kept apart, how issues and pull requests are written
and reviewed, and who merges, tags and releases.

## Depends on

[`standards.md`](standards.md), [`continuous-integration.md`](continuous-integration.md), [`../roadmap.md`](../roadmap.md) (RDM-5.1), [`../architecture/components.md`](../architecture/components.md) (ENG-2.1).

## FLU-1 Roles

| Role | Who | Responsibility |
|---|---|---|
| **Maintainer** | Eriberto (a human) | Approves the specification, reviews and **merges** pull requests, **creates tags and releases**, configures the repository. The final authority |
| **Specification author** | A Claude cloud session in this repository | Writes and corrects the specification; turns each task into an issue; reviews every implementation pull request. Never writes implementation code |
| **Implementer** | A Claude Code cloud session, one per issue | Implements one issue: branch, commits, push and pull request. Never merges, never tags, never changes the specification |
| **Ornis coordinator** | A session in the `ornis` repository | Keeps the common architecture. Does not change this repository |

- **FLU-1.0.** **One point of contact.** The maintainer talks only with the specification author. Implementers **never** address the maintainer: all their communication is with the specification author, in writing, in their issue and their pull request. The specification author brings to the maintainer whatever needs the maintainer's decision.
- **FLU-1.1.** Until the English specification enters the repository, the specification author is the maintainer's adviser in chat. From then on, it is the cloud session.
- **FLU-1.2.** The specification author talks with the maintainer in Spanish, in short and plain messages. Everything inside the repository stays in English (FLU-10).

## FLU-2 Who does what

| Action | Maintainer | Specification author | Implementer |
|---|---|---|---|
| Change the specification | Approves | Yes, by pull request | No; reports defects as an issue |
| Create issues | Yes | Yes, from specification tasks | Only to report a specification defect or a defect it found |
| Create branch, commit and push | — | `spec/<topic>` branches only | Yes, one branch per issue |
| Open a pull request | — | Specification pull requests | Implementation pull requests |
| Review a pull request | Decides with the specification author's report | Reviews every implementation pull request | Responds to the specification author's review |
| Talk to the maintainer | — | Yes: the only point of contact | **Never** |
| Follow issues, pull requests and merges | — | Yes, automatically (FLU-12) | Only its own |
| **Merge to `main`** | **Only the maintainer**, by hand, with "Squash and merge" | No (denied, FLU-5.2) | No (denied, FLU-5.2) |
| **Create a tag and release** | **Only the maintainer** | No (denied) | No (denied) |
| Change repository settings | **Only the maintainer** | No (denied) | No (denied) |
| Request something from Menura or Mergus | Sends it | Drafts it | No |

## FLU-3 Repository rules

- **FLU-3.1.** `main` is protected: no direct push, pull request required, blocking checks green, no force push and no deletion. Tags are protected: only the maintainer creates them.
- **FLU-3.2.** Only "Squash and merge" is allowed, and the branch is deleted on merge.
- **FLU-3.3.** Branch names: `issue-<number>-<short-name>` (implementation) and `spec/<topic>` (specification). Any other name fails CI.
- **FLU-3.4.** Commits follow Conventional Commits with the issue number: `feat(identity): validate token audience (#12)`. Types: `feat`, `fix`, `test`, `docs`, `refactor`, `chore`, `ci`.
- **FLU-3.5.** One issue produces one pull request. A pull request changes only what its issue asks for.
- **FLU-3.6.** After review starts, responses are new commits; history is never rewritten.

## FLU-4 Format of an implementation issue

Every implementation issue contains, in English:

1. The version and the specification file it implements.
2. The rule identifiers it covers.
3. **Read:** the exact files to read, and nothing else.
4. Executable acceptance criteria: the tests that must pass.
5. What is explicitly out of scope.
6. **Depends on** and **Parallel with:** the issues that must be merged first, and those that can run alongside.
7. **Files:** every file the pull request may change. An issue that adds a crate also lists its registration in `Cargo.toml`, in `deny.toml` and in the dependency graph test (ENG-2.1).

- **FLU-4.1.** Every issue carries exactly one of the labels `spec` or `impl`, which decides which session takes it. Other labels (`spec-defect`, `cross-module`) describe it and never assign it.
- **FLU-4.2.** An implementation issue is not created until the rules it covers are merged in the specification.
- **FLU-4.3.** Implementation issues are cut by type of work, medium or large: one area per issue (for example seals, encryption, storage or identity), neither a single small rule nor a whole version. One issue is one session and one pull request, so one round of CI, and the implementer keeps the context of one kind of work. An area is split only when it would not fit in one review. Before the issue is opened, the specification author checks every file the work will touch and lists each under **Files** (item 7), so the session is never blocked by a missing file. Before opening one, the specification author checks that no open or planned issue already covers its area, and extends that issue instead; an issue is never opened just because a specification batch merged.

## FLU-5 Separation between sessions

The specification author and the implementer use the same GitHub account, the maintainer's, and
GitHub cannot tell them apart. The separation is enforced by mechanisms that do not depend on the
agent's goodwill:

| ID | Mechanism | Enforced by |
|---|---|---|
| **FLU-5.1** | No direct write to `main` (FLU-3.1) | GitHub |
| **FLU-5.2** | The committed `.claude/settings.json` **denies** agents the commands that merge, approve, tag, create or change a release, push to `main`, force push, delete remote branches, change repository settings, or call the GitHub API directly. Reading a published release, as RDM-5.5 requires, is allowed | Claude Code |
| **FLU-5.3** | Scope by branch: a `spec/` branch changes only files inside the specification scope, and an `issue-` branch only files outside it | CI |
| **FLU-5.4** | Every commit made by an agent carries the `Co-Authored-By` trailer naming the AI | CI |
| **FLU-5.5** | One session per issue, by its label (FLU-4.1) | CI |

- **FLU-5.6.** **Specification scope:** `spec/`, `AGENTS.md`, `CLAUDE.md`, `.claude/`, `.github/ISSUE_TEMPLATE/`, `.github/PULL_REQUEST_TEMPLATE.md` and the programs that check the specification (index and examples).
- **FLU-5.7.** Sessions MUST be cloud sessions started in this repository, because only those apply `.claude/settings.json` from the first command.
- **FLU-5.8.** **A limit, stated plainly.** The rules of FLU-5.2 are a tool guard, not a sandbox: an agent that wrote its own program to call GitHub could evade them. That is why `AGENTS.md` forbids working around a denied command by any other means, why the specification author reviews every pull request, and why only the maintainer merges.
- **FLU-5.9.** If an agent is denied a command or a tool, it stops. An implementer reports it in its issue, for the specification author; the specification author takes it to the maintainer. Nobody reaches the same result through another command, another tool or a program of their own.

## FLU-6 Review of a pull request

- **FLU-6.1.** Every implementation pull request is reviewed twice:
  1. **The specification author** checks: that every rule of the issue has passing tests; that only the issue's files change; the engineering standards; security (identity first, nothing without an audit record, nothing without a receipt, values always as parameters); determinism; language; and that no behavior was invented. It posts one comment with its findings by severity: blocking, should fix, note. **It never approves and never merges.**
  2. **The maintainer** reads the pull request and the specification author's comment, and merges if satisfied.
- **FLU-6.2.** A pull request is merged only if: every rule of its issue has passing tests; CI is green; it changes no file outside its issue; and every deviation from the specification was raised as an issue, not hidden in code.
- **FLU-6.3.** A specification pull request is reviewed by the maintainer. If it changes a rule another module depends on, it carries the label `cross-module` and the specification author of that module is told through the maintainer.

## FLU-7 Doubts of the implementer

- **FLU-7.1.** What is invisible from outside a crate (private names, internal structures, test organization) is decided by the implementer and explained in the pull request.
- **FLU-7.2.** What is observable from outside (a result, an error code or its order, a contract field, security, determinism) is never decided in code: the implementer opens a `spec-defect` issue and waits for the specification author's answer.
- **FLU-7.3.** Every question, blocker or finding of the implementer is written in its issue or its pull request. The specification author answers there. The implementer neither waits for nor asks for an answer from the maintainer.

## FLU-8 Relation with other modules

- **FLU-8.1.** Accipiter never changes the repository of another module. Every request to Menura or Mergus is drafted by the specification author and sent by the maintainer.
- **FLU-8.2.** Accipiter depends only on what other modules have published: Menura releases and Mergus contracts. Never on their internal code or on an unmerged branch (RDM-5.1).
- **FLU-8.3.** A change in Menura or Mergus that affects Accipiter enters as a specification issue in this repository, with the label `cross-module`.

## FLU-9 Repository configuration

| Layer | Defined by | Implemented by | Changed by |
|---|---|---|---|
| What CI must check | This specification | — | Specification pull request, approved by the maintainer |
| Workflow files, `deny.toml`, lint configuration | This specification | Implementer, in the 0.1.0 issues | Implementation pull request, approved by the maintainer |
| GitHub settings (rules for `main` and tags, required checks, squash-only merge, branch deletion, issue labels) | This specification | **The maintainer**, running `scripts/setup_repository.sh`, which the specification author delivers before implementation starts | Only the maintainer |

- **FLU-9.1.** `CODEOWNERS` assigns the whole repository to the maintainer and, explicitly, `spec/`, `.github/`, `scripts/ci/`, `deny.toml`, lint configuration, `size-exceptions.toml`, `AGENTS.md`, `CLAUDE.md` and `.claude/`.
- **FLU-9.2.** An implementation pull request MUST NOT weaken a check: disable a lint, skip a test or widen an allowlist. If a check blocks legitimate work, the implementer opens a specification issue.

## FLU-10 Language

- **FLU-10.1.** English is the only language of the repository: code, identifiers, comments, documentation, commits, branches, issues, pull requests, review comments and error messages.
- **FLU-10.2.** The rule holds for every session and every account, whatever the language of the conversation with the maintainer.

## FLU-11 Who decides what, and how the maintainer is consulted

- **FLU-11.1.** **Technical** decisions are taken by the specification author: internal design, libraries within TEC-2, structure, formats, default values, and everything that does not change what the product promises. It records them in `spec/decisions/` with their reason.
- **FLU-11.2.** The maintainer is consulted only on decisions of **product, scope, risk and cost**: what enters or leaves a version, what is promised to the user, accepting a security or dependency risk, adding a service to operate, and changing something the maintainer already approved.
- **FLU-11.3.** **Always with a recommendation.** Every consultation of the maintainer MUST present: the problem in one sentence; the options, each with its consequence; **the option the specification author recommends, and why**; and what happens if nothing is decided. The maintainer is never asked an open question or handed a doubt without a proposal.
- **FLU-11.4.** If the maintainer does not answer, the specification author does not decide in the maintainer's place: it continues with the work that does not depend on that decision.

## FLU-12 Automatic follow-up by the specification author

- **FLU-12.1.** The specification author subscribes to the activity of the repository and follows it without being asked: issues opened and commented, pull requests opened and updated, CI results, and **merges**.
- **FLU-12.2.** On each event it acts as follows:

| Event | What the specification author does |
|---|---|
| An implementer asks or reports a blocker in its issue | Answers in the issue; if it is a specification defect, opens the specification pull request that corrects it |
| An implementation pull request is opened or updated | Reviews it (FLU-6.1) and posts its findings. If any is blocking, explains it to the implementer in the pull request |
| CI of a pull request fails | Checks that the implementer reacts; if the failure comes from the specification or from a check, corrects it through its own channel |
| A pull request is ready: CI green and no blocking finding | Tells the maintainer, in a short message, that it is ready to merge, with its recommendation |
| **The maintainer merges a pull request** | Closes what applies, updates the coverage scope, and prepares and opens the issues that depended on it (`Depends on`) |
| Menura or Mergus publish something that affects Accipiter | Opens a `cross-module` issue with its analysis and, if a decision is needed, consults under FLU-11.3 |
| Every gate of a version passes | Tells the maintainer the version is ready to tag, with the release notes prepared |

- **FLU-12.3.** Follow-up does not change who merges or who tags: the specification author prepares and notifies; **only the maintainer merges and tags** (FLU-2).
- **FLU-12.4.** The specification author subscribes to every open pull request with the session tool `subscribe_pr_activity`, which delivers its comments, reviews and CI results into the session. That subscription is per pull request: it does not cover new issues or issue comments. For those, and as a safety net, the specification author checks the state of the repository periodically, with a scheduled task of the session (`create_trigger`, at most hourly), and acts the same way. Creating that scheduled task needs the maintainer's explicit permission in the session; without it, the specification author sweeps the repository at the start of every turn and tells the maintainer that follow-up is not automatic. [Verified: tools of the Claude Code cloud session, 2026-11-28]
- **FLU-12.5.** The specification author keeps the state of the project (what is in progress, what waits for the maintainer, what is blocked) in the hand-over, `.claude/handoff.md` (FLU-14.2), so the maintainer sees it at a glance on request and the next specification session starts from it. No other file holds it.
- **FLU-12.6.** **One session per issue.** The specification author starts a new implementation session for each implementation issue, when the issues it depends on are merged. The session receives only the issue number and the instruction to follow `AGENTS.md`, because the issue holds everything it needs: what to read, the files it may change and the acceptance criteria (FLU-4). Two sessions work at the same time only when their issues list no common file; otherwise the second waits until the first is merged. The maintainer does not start it or converse with it. The tool is `create_session` of the cloud session, with this repository as `source_url`; the new session inherits the environment and records the specification author's session as its parent. [Verified: tools of the Claude Code cloud session, 2026-11-28]
- **FLU-12.7.** When the pull request of an issue is merged, or the issue is closed without one, the specification author archives the session of that issue. A session is never reused for another issue (FLU-5.5). The tool is `archive_session`; `list_sessions` with `children` lists the sessions the specification author started. [Verified: tools of the Claude Code cloud session, 2026-11-28]
- **FLU-12.8.** If the specification author cannot start or archive a session with the tools it has, it does not look for another way: it tells the maintainer, with the exact steps to do it by hand.
- **FLU-12.9.** **How a specification session starts.** Before any other work, the specification author reads `AGENTS.md`, `.claude/handoff.md`, `.claude/lessons.md` and the neighbors of RDM-5.5, then writes in `.claude/handoff.md`, with the date: the last release of each neighbor and what the next version of Accipiter needs from it.
- **FLU-12.10.** **The platform at every session start.** `ornis`, the installer of the platform, asks Accipiter for what installations need in one request issue of this repository, #348, and keeps the board of the dependencies between modules in `eribertocz/ornis#28`. At the start of every specification session, after FLU-12.9, the specification author:
  1. reads every comment of #348 and answers there;
  2. reads the board and acts on every yellow or red row where Accipiter is the module the others wait for, and tells the maintainer of it with a recommendation (FLU-11.3);
  3. keeps in `roadmap.md` (RDM-5) what Accipiter needs from the other modules, with their versions and dates, because `ornis` copies the board from there;
  4. when a version or a date Accipiter promised changes, says it on #348 the same day.
- **FLU-12.11.** **One round of CI at a time.** The runners are shared by every module of the platform (`ornis` DEP-4). The specification author lets the code checks of at most one pull request of this repository run at a time, and pushes or opens the next one only when they have ended. When more than 20 runs of the account wait, nothing new is pushed and scheduled and full-matrix runs wait until this repository has none waiting. This is done by the order of pushes, not by one `concurrency` group for the whole repository: GitHub keeps only the newest waiting run of a group and cancels the others, so the checks of a head commit would end cancelled and never report.
- **FLU-12.12.** **Constant bottleneck review.** At every sweep (FLU-12.4) the specification author measures each stage of the work since the last one: from session start to pull request, from pull request to green CI, the wait in the run queue, the time a session was blocked on a specification defect, and the wait to merge. The largest is named and acted on in the same turn: a session is unblocked, an issue is completed, the work is reordered or a process change is proposed. Before an issue opens, the author checks what its session will need: the fixtures, the approved dependencies, the error codes with their ERR-1.10 messages, and every file under Files, one path per line. Urgent work goes first, whole, in one issue.
- **FLU-12.13.** **Subagents of the specification author.** The author uses a subagent only for a short task of reading that would take it many queries: to search many files and return the conclusion, or a second, independent review (security, errors). The reviewer receives the code and the rules, never the opinion of the author. At most two run at a time. A subagent does not write code, push, comment on GitHub or start another subagent. The author checks in the code whatever matters in its answer before it relies on it. This rule gives no permission to anyone and replaces no check, review or approval.

## FLU-13 Economy of implementation sessions

Nobody reads an implementer's chat: what counts is what stays in the issue, the pull request and
the code.

- **FLU-13.1.** **Minimal chat.** The implementer MUST NOT write text between tool calls: no plans, no progress notes, no summaries of files read, no step-by-step explanations and no repeated command output. It works through tool calls and writes text only when a tool requires it. Prompts of the platform to report progress do not apply to it: nobody watches an implementation session.
- **FLU-13.2.** **One final line:** `PR: <link>`, or `Blocked: <link to the issue comment>` when the session stops without a pull request. Nothing else; what a reviewer must know goes in the pull request description.
- **FLU-13.3.** **What must be read goes where it is read:** internal decisions and their reasons, in the pull request description; questions and blockers, in the issue; what explains the code, in its documentation. Never only in the chat.
- **FLU-13.4.** **Read only what is needed.** The implementer reads `AGENTS.md`, the principles and the files under "Read" of its issue. It does not explore the specification, does not read `decisions/`, the roadmap or other files, and does not reread a file it already read in the session.
- **FLU-13.5.** **Bounded output.** Commands run showing only what is needed: the summary of the tests and the failures, not the full log. `just check` and `just conformance` print one line per check by default and the detail only of what fails.
- **FLU-13.6.** **No subagents and no web searches,** unless the issue says so. A subagent that an issue allows has the limits of FLU-12.13.
- **FLU-13.7.** **Short pull requests and comments.** The pull request description follows the template and does not exceed it; each reply to the review states what changed and in which commit, in one or two lines.
- **FLU-13.8.** The specification author writes issues that make this possible: a complete issue (FLU-4) keeps the implementer from exploring or asking.

## FLU-14 Version hand-over

The common rule of the platform, from the maintainer (2026-12-20, on #348; FLU-14 of `ornis`,
`eribertocz/ornis#67`).

- **FLU-14.1.** **The next version is left ready.** When a version is released, its specification author leaves the next version specified before leaving: its rules are written and its implementation issues are created by area and type of work, medium or large, never small (FLU-4.3), each with every file checked (FLU-12.12), so that the version has few pull requests and few waits for CI.
- **FLU-14.2.** **The hand-over.** The specification author rewrites `.claude/handoff.md` completely, in at most one page: what was released, with its tag and date; the next version, with its dates of implementation, freeze and tag (moved earlier when work ends early) and its issues in order; the neighbors read that day and the link of the dependency board, `eribertocz/ornis#28`; open items; requests to other modules and their answers; the maintainer's decisions since the last hand-over; decisions pending; points to verify.
- **FLU-14.3.** **The recipe.** The specification author adds to `.claude/lessons.md`, which grows and is never rewritten whole. Each entry is one rule: what made the work faster and the good practices applied; every mistake, with how to avoid it; how to work with implementation sessions and with the maintainer; the economy of tokens; optionally, what is particular to this repository.
- **FLU-14.4.** **Everything closed.** At the hand-over no session works, no pull request is open without a written reason and no old scheduled task remains.
- **FLU-14.5.** **The next author continues.** The next specification author reads `AGENTS.md`, the hand-over and the recipe (FLU-12.9). The version is already specified: it reviews it, fixes the gaps and starts; it never redoes what is done.
- **FLU-14.6.** **One place.** The hand-over lives only in `.claude/handoff.md` and the recipe only in `.claude/lessons.md`, with the same names in every repository of the platform. Any other file or rule that says the same is moved into them and removed.

## Files the specification author delivers before 0.1.0

| File | Content |
|---|---|
| `AGENTS.md` | The mandatory rules for agents: role, what to read, what never to do, standards, workflow, doubts and session economy |
| `CLAUDE.md` | One line: `@AGENTS.md` |
| `.claude/settings.json` | The denied commands of FLU-5.2 |
| `.github/ISSUE_TEMPLATE/implementation.md`, `spec-defect.md` | Templates of FLU-4 |
| `.github/PULL_REQUEST_TEMPLATE.md` | Issue, rules and the tests that cover them, what changed, what stayed out, checklist |
| `.github/CODEOWNERS` | FLU-9.1 |
| `.github/specification-scope.txt` | The paths of FLU-5.6, read by the `scope` check |
| `scripts/setup_repository.sh` | The GitHub settings of FLU-9, for the maintainer to run |
| `.claude/skills/implement-issue`, `review-pr`, `add-conformance-case` | Procedures of the sessions |

## Commands denied to agents (FLU-5.2)

Merging or approving pull requests; publishing releases; creating, pushing or deleting tags;
pushing to `main` in any form; force pushing; deleting remote branches; changing rulesets, issue
labels, secrets, variables or workflows of the repository; downloading with `curl` or `wget`; and
calling the GitHub API directly for any of those actions.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A branch named `feature/x` | CI fails | FLU-3.3 |
| 2 | An `issue-…` branch that changes `spec/` | CI fails | FLU-5.3 |
| 3 | A `spec/…` branch that changes code | CI fails | FLU-5.3 |
| 4 | An agent commit without `Co-Authored-By` | CI fails | FLU-5.4 |
| 5 | An issue with neither `spec` nor `impl`, or with both | CI fails | FLU-5.5 |
| 6 | An agent tries to merge a pull request | Command denied | FLU-5.2 |
| 7 | An agent tries to create a tag | Command denied | FLU-5.2 |
| 8 | Direct push to `main` | Rejected by GitHub | FLU-3.1 |
| 9 | A pull request that disables a lint | CI fails or the review blocks it | FLU-9.2 |
| 10 | An implementer writes a question addressed to the maintainer | The review flags it; the specification author answers | FLU-1.0 |
| 11 | A consultation of the maintainer without a recommendation | Does not meet the consultation template | FLU-11.3 |
| 12 | A pull request two issues depend on is merged | The specification author opens those issues without being asked | FLU-12.2 |
| 13 | `just check` with everything green | One line per check, no full logs | FLU-13.5 |
| 14 | An implementation session ends | Its final message is one line; decisions are in the pull request | FLU-13.2, FLU-13.3 |
| 15 | Two issues are ready to implement | Two sessions, one per issue, started by the specification author | FLU-12.6 |
| 16 | The pull request of an issue is merged | The specification author archives the session of that issue | FLU-12.7 |
| 17 | The target date of a version promised to `ornis` moves | A comment on #348 the same day | FLU-12.10 |
| 18 | The code checks of one pull request are running and a second pull request is ready | The second is pushed only after the first ends | FLU-12.11 |
| 19 | A session blocked for 20 minutes on a missing error message | The next sweep names it and the author resolves it in that turn | FLU-12.12 |
| 20 | Two issues are ready and both list `Cargo.lock` or the same crate | The second session starts when the first is merged | FLU-12.6 |
| 21 | A subagent reports a security error | The author reads that code before it writes the finding | FLU-12.13 |
