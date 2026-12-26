# 0132 — The MCP door of 0.10.0

**Decided by:** Specification author (technical decision, FLU-11.1); the move of `result_ref` to 0.11.0, by the maintainer when this is merged (FLU-11.3). **Date:** 2026-12-26. **Status:** accepted.

## Context

The rules of the MCP door were written before the revision `2026-07-28` of the protocol had an official
suite, and before the API door existed. Read again against both, they left open how a client finds the
authorization server of this door, which check answers first, what each tool takes and answers, and where
a large result is kept. Verified on 2026-12-26 against the published revision, `rmcp` 3.17.0 and the
suite `@modelcontextprotocol/conformance` 0.2.0.

## Decision

- **A resource identifier of its own** (MCP-2.4a, MCP-2.4b), because an MCP client refuses a server whose
  metadata names another address. A token for one door does not open the other.
- **The tools are the functions of the API door** (MCP-3.8): same arguments and same documents, so there is
  one contract to keep, and the parity of the doors can be tested.
- **No SDK** (TEC-3.3): three methods without state, written over `serde_json`.
- **`accipiter-http` and `accipiter-functions`** (ENG-1.6): a door does not depend on another, and neither the
  serving of HTTP nor the documents of each function must exist twice.
- **The official suite, in what applies to a server with tools alone** (TST-3.3). The whole suite cannot
  pass: it asks for resources, prompts and invented tools.
- **`result_ref` moves to 0.11.0.** It needs a stored result, with its key, its quota, its expiry and the
  check of the permissions at the collection. All of that is JOB-3, which arrives in 0.11.0. In 0.10.0 a
  large result gives the number of rows, the columns and the receipt, and no row.
- **The mark of personal data in the catalog** (DIS-1.5a), the request of #501, is the one that the audit log
  already calculates.
- **Deprecation** (CON-1.6), finding F-25 (#285).

## Alternatives rejected

- **`rmcp`:** it brings its own HTTP server, sessions and older versions, all of which would have to be
  turned off and watched at each update.
- **One audience for both doors:** a token given to an assistant would also open the administration of the
  API door if its scopes allowed it.
- **Storing large results in 0.10.0:** the storage of the jobs written twice, or written early without the
  rest of its rules.

## Consequences

- An issuer registers a second resource for this door, except those with `expected_audience`.
- `accipiter.catalog` goes to 1.1.0, and every `catalog_version` changes once.
- The table of dependencies loses `rmcp`; no new dependency enters.
