# Accipiter specification

Accipiter is the semantic query service of the Ornis platform. This specification is normative
for its reference implementation.

## How to read it

- **Implementers** read `AGENTS.md`, [`02-principles.md`](02-principles.md) and the files that
  their issue lists under **Read**. Nothing else.
- **The specification author** reads everything.
- `INDEX.md` and every file under `reference/` are generated. Never edit them by hand.
- `roadmap.md` and `decisions/` explain order and reasons. No issue lists them under **Read**:
  every decision is already written into the rules it affects.
- **Product and process.** The files under `engineering/`, `roadmap.md`, `coverage/` and this
  file's conventions state how Accipiter is built, tested and released: they bind the work, not
  the product, and their rules are exempt from the coverage scope (`coverage/exempt.md`). Every
  other rule file states the product only: no process rule and no dated status of a neighbor;
  the status of the neighbors is kept on the dependency board (`eribertocz/ornis#28`) and in
  `.claude/handoff.md`.

## File template

Every rule file has the same sections, in this order:

1. **Purpose**: one paragraph.
2. **Depends on**: the exact list of other specification files this file refers to.
3. **Rules**, grouped under `## <PREFIX>-<n>` headings.
4. **Fields, configuration and codes** owned by this file.
5. **Test cases**: one row is at least one conformance case or named test.
6. **Open verification** (only while something is still to be checked against an external source).

A rule file targets 300 lines and never exceeds 500.

## CNV-1 Obligation words

- **CNV-1.1.** MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119 and RFC 8174.
  Departing from a SHOULD requires a written reason.
- **CNV-1.2.** Only sentences with these words are rules. Everything else is explanation.

## CNV-2 Rule identifiers

- **CNV-2.1.** Every rule has an identifier `PREFIX-section.number` (for example `IDN-3.5`). An
  identifier is stable: it is never renumbered or reused. A removed rule leaves its number empty,
  with the note "withdrawn".
- **CNV-2.2.** Every rule MUST have at least one test whose name contains its identifier.
- **CNV-2.3.** Prefixes:

| Prefix | Subject | Prefix | Subject |
|---|---|---|---|
| PRI | Principles | DIS | Discover (not `DSC`: Menura uses that prefix) |
| CNV | Conventions | LIM | Limits, lanes and worker processes |
| CON | Contracts | API | API door |
| IDN | Identity and permissions | MCP | MCP door |
| REC | Request path | JOB | Jobs |
| ERR | Errors | ADM | Administration and repeat |
| EXD | DuckDB executor | EXC | ClickHouse executor |
| SES | Session | SQL | SQL door |
| AUD | Audit log | OPS | Operation and storage |
| RCP | Receipt | TST | Testing |
| CCH | Cache | TEC | Technology |
| RDM | Roadmap | ENG | Engineering standards |
| FLU | Development workflow | CIN | Continuous integration and release |
| CFS | Conformance suite | THR | Threat model |

- **CNV-2.4.** **One rule, one checkable statement.** A rule, from its identifier to the end of its line, is at most 2,000 characters. A longer one is split into lettered rules (`ADM-2.9a`), each with its own test; the new identifiers enter the version in which their tests are written, and the rule they came from keeps its identifier and its version (CNV-2.1). The check `spec-structure` fails on a longer rule.
- **CNV-2.5.** **No mark to verify in a delivered rule.** A `[To verify]` mark (CNV-5) MUST NOT stand in a rule of a version earlier than the workspace version (CFS-4.5), nor in an exempt rule (CFS-4.3), nor in a table of a file that such a rule owns; at a release (CIN-4.2), nor in a rule of the workspace version. The check `spec-structure` fails otherwise.

## CNV-3 Technical identifiers

- **CNV-3.1.** Error codes, field names, scope names, configuration keys, command names and
  contract names are written in English and are part of the contracts.
- **CNV-3.2.** Accipiter error codes have the form `ACC_<AREA>_<NAME>`, in upper case (for
  example `ACC_IDN_TOKEN_EXPIRED`). Menura codes are passed through unchanged, in their own form.

## CNV-4 Vocabulary

| Term | Meaning | Standard |
|---|---|---|
| Access token | The signed credential a client presents | OAuth 2.1 |
| Issuer | The identity provider that issued an access token | OAuth 2.1, OpenID Connect |
| Scope | A service permission carried by the access token | OAuth 2.1 |
| Door | A protocol front end of Accipiter: API, MCP or SQL | Own |
| Core | The component that runs the request path | Own |
| Session ticket | A signed document that pins model, publication, reference time and time zone | Own |
| Receipt | The signed proof that accompanies every result | Own |
| Fingerprint | The order-independent hash of a result | Own |
| Audit log | The append-only, chained and sealed record of everything Accipiter did | Own |
| Cache key | `cache_key.key` of the compiled plan | Menura PLN-3 |
| Publication | A data publication of Mergus, identified by `manifest_id` | Mergus |
| Data version | `data_token` of a table | Mergus MG-REQ-0251 |
| Live table | A table without data versions | Mergus |
| Lane | A class of traffic with its own capacity and limits | Own |
| Worker process | A separate process that runs one DuckDB query at a time | Own |
| Reference time | The "now" of a request, `reference_time` | Menura QRY-2 |

The full list is in [`glossary.md`](glossary.md).

## CNV-5 Marks

- **[Verified: source, date]**: checked against the named source on that date.
- **[To verify]**: MUST be checked before the rule is implemented (CNV-2.5); listed again under
  "Open verification" at the end of its file.
- **[Default]**: a default value chosen by the specification author; the maintainer may change it.
