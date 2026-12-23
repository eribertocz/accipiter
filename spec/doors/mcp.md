# MCP door

## Purpose

The read-only door for AI agents of other makers (Nucifraga uses the API door), over the Model Context Protocol
2026-07-28: transport, results, protection against hidden instructions in data, errors, and long
queries. The list of tools is in `mcp-tools.md`.

## Depends on

[`mcp-tools.md`](mcp-tools.md) (MCP-3), [`api/transport.md`](api/transport.md) (API-2.1, API-2.2), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-1.2, REC-1.4, REC-3.3, REC-12.1), [`../behavior/identity/`](../behavior/identity/token-validation.md), [`../behavior/limits/lanes-and-fairness.md`](../behavior/limits/lanes-and-fairness.md) (LIM-2.2), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.5), [`../behavior/discover/catalog.md`](../behavior/discover/catalog.md) (DIS-10.1a).

**[Verified: MCP specification 2026-07-28, changelog, tools and transport pages, 2026-11-28]**

| Fact | Consequence for Accipiter |
|---|---|
| The protocol has no sessions and no initial handshake: each request is self-contained and carries its version and the client capabilities in `_meta` | Any replica of Accipiter serves any request |
| A server that needs state between calls hands out an explicit identifier, which the model passes as an argument | The session ticket of Accipiter is exactly that |
| The server MUST implement `server/discover` | MCP-2.3 |
| The list of tools MUST NOT vary per connection, but MAY vary with the authorization presented; it SHOULD have a deterministic order | MCP-3.2 |
| Results of `tools/list` carry mandatory `ttlMs` and `cacheScope` | MCP-3.4 |
| Every result carries `resultType` | MCP-4.1 |
| A tool execution error goes as a result with `isError: true`; a protocol error, as a JSON-RPC error | MCP-6 |
| With `outputSchema`, the server MUST deliver conforming `structuredContent`, and SHOULD repeat it as JSON text | MCP-4.2 |
| The server MUST validate inputs, control access, limit rate and sanitize outputs | `behavior/identity/`, `behavior/request-path.md`, `behavior/limits/`, and MCP-5 |
| HTTP requests require the headers `Mcp-Method` and `Mcp-Name` | MCP-2.2 |
| Long tasks are an official extension (`io.modelcontextprotocol/tasks`) with `tasks/get`, `tasks/update` and `tasks/cancel` | MCP-7 |
| Removed or discouraged: sessions, `ping`, logging through the protocol, roots and sampling | Accipiter uses none |

## MCP-1 Principles

- **MCP-1.1.** The MCP door only translates (REC-1.2). Each tool corresponds to one function of the core and passes through the same request path.
- **MCP-1.2.** **Read-only.** No tool modifies the model, the data, the configuration or the cache. No tool requires `accipiter:audit`, `accipiter:operate` or `accipiter:admin`, and those functions MUST NOT exist in this door even if the token carries those scopes (IDN-6.7).
- **MCP-1.3.** Accipiter contains no artificial intelligence. It does not ask the client to generate text (sampling) or to ask the user: it MUST never return an `input_required` result.
- **MCP-1.4.** Every request through this door goes to the lane `agents`, or to `external` if the issuer is external (LIM-2.2).
- **MCP-1.5.** The door can be turned off by configuration.

## MCP-2 Transport

- **MCP-2.1.** Transport: Streamable HTTP only, at the path `/mcp`, with the same encryption rules as the API door (API-2.1, API-2.2). The standard input and output transport is not offered.
- **MCP-2.2.** Accipiter accepts only the protocol version `2026-07-28`. Another version receives 400 with the protocol error `UnsupportedProtocolVersion`, which lists the supported versions. The headers `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` are mandatory and MUST match the body; if they are missing or do not match, 400 with the error `HeaderMismatch` (`-32020`). A method that is not implemented answers 404 with `-32601`. `GET` and `DELETE` requests to `/mcp` answer 405; a header `Mcp-Session-Id` is ignored.
- **MCP-2.3.** Accipiter implements `server/discover`, which advertises: version `2026-07-28`, the capability `tools` with `listChanged = false`, and its identity (name and version). It advertises no resources, prompts or subscriptions **[Default: tools only in the MVP]**.
- **MCP-2.4.** Authorization follows `behavior/identity/` in full: token on every request, audience validation, 401 with `WWW-Authenticate` and `resource_metadata`, 403 for insufficient scope.
- **MCP-2.5.** Every request is validated against the list of allowed origins of this door. If it carries the header `Origin` and it is not in the list, the answer is 403. With the list empty (the default), every request with `Origin` is rejected: server-side agents do not send it. The MCP specification requires validating `Origin` against DNS rebinding attacks and answering 403.
- **MCP-2.6.** Accipiter accepts `traceparent` in `_meta` for its traces (REC-3.3) and identifies itself in `_meta` of each result.
- **MCP-2.7.** No tool parameter is copied to HTTP headers: Accipiter does not use `x-mcp-header`.

## MCP-4 Results

- **MCP-4.1.** Every result carries `resultType = "complete"`.
- **MCP-4.2.** The result goes in `structuredContent`, conforming to the `outputSchema` of the tool, and is repeated as a single text block with the same JSON.
- **MCP-4.3.** **Inline result.** The tool `query` returns the rows in `structuredContent` only if the complete result exceeds neither 500 rows nor 256 KiB **[Default]**. The columns and the receipt go with the rows.
- **MCP-4.4.** **Large result.** If it exceeds that size, NO row is delivered (REC-1.4: never a truncated result). What is returned: the number of rows, the columns, the receipt and a reference (`result_ref`) to obtain the complete result through the API door. The response states `inline = false`, so that the agent can narrow its question or summarize it with another query.
- **MCP-4.5.** The reference of MCP-4.4 is an identifier, not an address with secrets: collecting the result through the API requires the token of the same user.
- **MCP-4.6.** Values follow the table of the `json` format (`contracts/result.md`): decimals and large integers as strings.

## MCP-5 Protection against hidden instructions in data

- **MCP-5.1.** Every text that comes from the model (labels, descriptions, `ai_context`) or from the data (values) is delivered **only** as the value of a field of `structuredContent` whose schema declares it as data. Accipiter MUST NOT insert it into explanatory texts, tool descriptions or error messages.
- **MCP-5.1a.** `ai_context` is delivered as in the catalog: its `value` with the mark `trust: "untrusted_model_content"` of Menura, without its `source` and without interpreting it (DIS-10.1a).
- **MCP-5.2.** Accipiter writes no prose in its results. The text block is the JSON of MCP-4.2, with no added sentences.
- **MCP-5.3.** Each `outputSchema` marks the fields of external origin with the property `x-accipiter-origin`, with the value `model` or `data`, so that the client can treat them as untrusted content.
- **MCP-5.4.** Error messages are fixed texts per code (ERR-1.5). They repeat neither the text the agent sent nor data values.
- **MCP-5.5.** Control characters in texts of the model or of the data are delivered escaped according to JSON; Accipiter interprets no format inside them.

## MCP-6 Errors

- **MCP-6.1.** A failure of the request path (invalid question, limit, timeout, data store unavailable) is returned as a result with `isError: true` and the `accipiter.error` document in `structuredContent`. The agent can therefore read the code and correct.
- **MCP-6.2.** A malformed request, an unknown tool or an argument that does not meet the schema is returned as a JSON-RPC error (`-32602`), according to the protocol.
- **MCP-6.3.** Identity and scope failures are returned in HTTP (401, 403), before the message is processed (MCP-2.4).
- **MCP-6.4.** The codes of Accipiter do not use the range of JSON-RPC codes reserved to the MCP specification (`-32020` to `-32099`).

## MCP-7 Long queries and cancellation

- **MCP-7.1.** The guaranteed way is explicit tools: `start_query` creates a background job (it requires `accipiter:background`) and returns its identifier; `get_status` reports the status and the progress; `get_result` delivers the result as in MCP-4.3 and MCP-4.4; `cancel` cancels it.
- **MCP-7.2.** During a call to `query`, Accipiter MAY send progress notifications through the stream of the response, if the client asked for them.
- **MCP-7.3.** Closing the response stream of a request is equivalent to cancelling it: Accipiter cancels the query (REC-12.1) and MUST NOT send anything more for that request. Streams are not resumed.
- **MCP-7.4.** The official tasks extension (`io.modelcontextprotocol/tasks`: `tasks/get`, `tasks/update`, `tasks/cancel`) is not offered in the MVP **[Default]**. Its adoption is voluntary for client and server, its cancellation is cooperative, and the tools of MCP-7.1 cover the same with a behavior Accipiter controls. It is re-evaluated when the Rust SDK supports it.
- **MCP-7.5.** Export: the tool `start_export` creates the job (it requires `accipiter:export`) and returns an identifier. The file is downloaded through the API door, with a token.

## Fields, configuration and codes

```toml
[doors.mcp]
enabled = true
listen = "0.0.0.0:8444"
allowed_origins = []
inline_max_rows = 500
inline_max_bytes = "256KB"
tools_ttl_seconds = 3600
```

Other failures use the codes of the other files or the errors of the protocol itself.

| Code | Rule | Class |
|---|---|---|
| `ACC_MCP_ORIGIN_NOT_ALLOWED` | MCP-2.5 | `forbidden` |
| `ACC_MCP_RESULT_REF_NOT_FOUND` | MCP-4.5 | `not_found` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The same query through MCP and through the API | Same values, same fingerprint | MCP-1.1 |
| 2 | A token with `accipiter:admin` | The list offers no administration tool | MCP-1.2 |
| 3 | A call to a nonexistent administration tool | JSON-RPC error of unknown tool | MCP-1.2, MCP-6.2 |
| 4 | Two consecutive requests to two different replicas | Both are served | MCP-1.1 |
| 5 | Protocol version `2025-11-25` | Unsupported version error | MCP-2.2 |
| 6 | `Mcp-Name` different from the name in the body | Header error | MCP-2.2 |
| 7 | A request with no token | 401 with `resource_metadata` | MCP-2.4 |
| 8 | A token issued for another service | 401 | MCP-2.4 |
| 9 | `server/discover` | Only the capability `tools` | MCP-2.3 |
| 10 | A data value with instruction text | Only as the value of a field marked `data` | MCP-5.1 |
| 11 | A result of 100 rows | Inline, with receipt | MCP-4.3 |
| 12 | A result of 10 000 rows | `inline = false`, no row, with `result_ref` and receipt | MCP-4.4 |
| 13 | A `result_ref` collected by another user in the API | 404 | MCP-4.5 |
| 14 | A question Menura rejects | `isError: true` with the Menura code | MCP-6.1 |
| 15 | Any result | `resultType = "complete"`; never `input_required` | MCP-1.3, MCP-4.1 |
| 16 | The `structuredContent` of each tool | Meets its `outputSchema` | MCP-4.2 |
| 17 | An internal employee through MCP | Lane `agents` | MCP-1.4 |
| 18 | An agent in a loop | Braked by the limits of its lane and its quota | LIM-4 |
| 19 | The response is cut during `query` | The query is cancelled in the data store | MCP-7.3 |
| 20 | `start_query` without `accipiter:background` | 403 | MCP-7.1 |
| 21 | An error message for an argument with malicious text | Does not repeat that text | MCP-5.4 |
| 22 | The door turned off | The port does not listen | MCP-1.5 |
| 23 | A request with `Origin: https://attacker.example` | 403 | MCP-2.5 |
| 24 | `GET /mcp` | 405 | MCP-2.2 |
| 25 | `Mcp-Method` is missing | 400, `-32020` | MCP-2.2 |

## Open verification

- TEC-3.3: the conformance tier of the Rust SDK (`rmcp`) and how the official conformance suite is run.
