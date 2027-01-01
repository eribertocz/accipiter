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
| A client compares the `resource` of the metadata with the address it uses, and refuses another **[Verified: scenario `auth/resource-mismatch` of the official suite 0.2.0, 2026-12-26]** | MCP-2.4a |
| `_meta` of a request MUST carry the version and `clientCapabilities`; `clientInfo` is only recommended | MCP-2.2a |
| Long tasks are an official extension (`io.modelcontextprotocol/tasks`) with `tasks/get`, `tasks/update` and `tasks/cancel` | MCP-7 |
| Removed or discouraged: sessions, `ping`, logging through the protocol, roots and sampling | Accipiter uses none |

## MCP-1 Principles

- **MCP-1.1.** The MCP door only translates (REC-1.2). Each tool corresponds to one function of the core and passes through the same request path.
- **MCP-1.2.** **Read-only.** No tool modifies the model, the data, the configuration or the cache. No tool requires `accipiter:audit`, `accipiter:operate` or `accipiter:admin`, and those functions MUST NOT exist in this door even if the token carries those scopes (IDN-6.7).
- **MCP-1.3.** Accipiter contains no artificial intelligence. It does not ask the client to generate text (sampling) or to ask the user: it MUST never return an `input_required` result.
- **MCP-1.4.** Every request through this door goes to the lane `agents`, or to `external` if LIM-2.2 sends its issuer there.
- **MCP-1.5.** The door is off unless `doors.mcp.enabled = true`. Off, its port does not listen. It needs the API door on, which serves the health checks, the probe and `/dev/token`: with `doors.api` off, `doors.mcp.enabled = true` is `value not allowed`. The lines of the start that name a door name the one that failed.

## MCP-2 Transport

- **MCP-2.1.** Transport: Streamable HTTP only, at the path `/mcp` of a port of its own, with the rules of the API door for encryption, connections and headers of a response (API-1.3, API-2.1, API-2.2, API-2.2a, API-2.6, API-2.7, API-2.10, API-2.12). `[doors.mcp.tls]` has the keys of `[doors.api.tls]`; when it is absent, this door uses those of the API door. The standard input and output transport is not offered. The only other path is the metadata of MCP-2.4a.
- **MCP-2.1a.** **One message, one answer.** The body of a `POST` is one JSON-RPC request in UTF-8, with the maximum of REC-2.5. A batch or a JSON-RPC response is not a request. A JSON-RPC notification that passes checks 1 to 4 of MCP-2.2a answers 202 without a body and does nothing. A request answers `application/json` with one JSON-RPC response, except in the case of MCP-7.2. The door keeps nothing between two requests.
- **MCP-2.2.** Accipiter accepts only the protocol version `2026-07-28`. The headers `MCP-Protocol-Version` and `Mcp-Method`, and `Mcp-Name` in `tools/call`, are mandatory and MUST match the body, `Mcp-Name` once decoded as the protocol states. `GET` and `DELETE` to `/mcp` answer 405; a header `Mcp-Session-Id` is ignored.
- **MCP-2.2a.** **Order of the checks.** `ACC_LIM_OVERLOADED` (LIM-10.1) comes before all of them. The first check that fails answers:

  | # | Check | Answer |
  |---|---|---|
  | 1 | Origin (MCP-2.5) | 403 `ACC_MCP_ORIGIN_NOT_ALLOWED` |
  | 2 | Brake, place of the token and token (IDN-11.7, IDN-1.5, IDN-3) | As in the API door |
  | 3 | Path; method; no query string | 404; 405; `ACC_API_UNKNOWN_PARAMETER` |
  | 4 | Media type; size | 415; `ACC_REC_REQUEST_TOO_LARGE` |
  | 5 | JSON; a JSON-RPC 2.0 request. A notification ends here, with 202 | 400 `-32700`; 400 `-32600` |
  | 6 | `params._meta` with the version, a string, and `clientCapabilities`, an object. `clientInfo` is optional | 400 `-32602` |
  | 7 | The headers of MCP-2.2 | 400 `-32020` |
  | 8 | The protocol version | 400 `-32022`, with `supported` and `requested` in `data` |
  | 9 | The method: `server/discover`, `tools/list` or `tools/call` | 404 `-32601` |
  | 10 | The tool exists in this version (MCP-3.1) | 400 `-32602` |
  | 11 | The scopes of the tool (MCP-6.3) | 403 |
  | 12 | The arguments (MCP-3.5) | 400 `-32602` |

  Checks 1 to 4 and 11 answer the document of ERR-3.1; the others, a JSON-RPC error with the `id` of the request, or `null` when it could not be read. `requested` is the only text of the client that any of them repeats, and only when it has at most 64 visible ASCII characters; otherwise it is an empty string. The body is read within its limit before check 2, and until check 5 it is interpreted only to find a token out of place (IDN-1.5). `Accept` decides nothing but MCP-7.2.
- **MCP-2.2b.** **What is recorded.** The brake counts the failures of all the doors together. A rejection by checks 2 to 10 leaves the record of AUD-2.2 with `purpose = "discover"` and without `asked.action`, because the function is not known yet; from check 11, the record has the purpose and the `operationId` of the function of the tool (MCP-3.8). The 403 of check 1, a preflight, a notification, and a `server/discover` or `tools/list` that is answered leave no record: they come before the function or give nothing of the company (exception of REC-11.1). The code of a rejection answered as a JSON-RPC error is that code as text, such as `"-32601"`: what the client received. In the metrics, its class is `not_found` for `-32601` and `invalid_request` for the others.
- **MCP-2.3.** Accipiter implements `server/discover`, which any valid token may call. It answers `supportedVersions = ["2026-07-28"]`, the capability `tools` with `listChanged = false`, `ttlMs` as in MCP-3.4 and `cacheScope = "public"`. It has no `instructions`, and advertises no resources, prompts, subscriptions nor extensions **[Default: tools only in the MVP]**.
- **MCP-2.4.** Authorization follows `behavior/identity/` in full: token on every request, audience validation, 401 with `WWW-Authenticate` and `resource_metadata`, 403 for insufficient scope.
- **MCP-2.4a.** **An identifier of its own.** An MCP client refuses a server whose metadata names another address, so this door has its own resource identifier, `doors.mcp.resource`: the address its clients use, `https://<host>[:<port>]/mcp`, or `http://localhost:<port>/mcp`, with the port of this door, in the case of API-2.2a and in development mode, where this door also listens without encryption on the local interface only (IDN-12.4). It is mandatory when the door is on, and different from `identity.resource`. The door serves the document of IDN-11.2 with that `resource`, without a token, at `/.well-known/oauth-protected-resource/mcp` and at `/.well-known/oauth-protected-resource`, and `resource_metadata` names the first.
- **MCP-2.4b.** **Audience.** At this door the audience of IDN-3.7 is `doors.mcp.resource`, and `identity.resource` at the others: a token for one door is not valid at the other. An issuer with `expected_audience` (IDN-2.2) keeps it at every door. In development mode, `POST /dev/token` accepts one more optional member, `resource`, equal to either identifier, which is the `aud` of the token; `identity.resource` when absent. `accipiter identity explain` accepts either identifier, and its line `ok audience` ends with `api` or `mcp` when the two differ for that issuer.
- **MCP-2.5.** Every request is validated against the list of allowed origins of this door. If it carries the header `Origin` and it is not in the list, the answer is 403. With the list empty (the default), every request with `Origin` is rejected: server-side agents do not send it. To an origin in the list the door answers the preflight and sends the headers of API-2.6, with `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` also among the allowed ones. The MCP specification requires validating `Origin` against DNS rebinding attacks and answering 403.
- **MCP-2.6.** Accipiter accepts `traceparent` in `_meta` for its traces (REC-3.3), before the header of the same name, and every result carries `_meta` with `io.modelcontextprotocol/serverInfo`: the name `accipiter` and its version.
- **MCP-2.7.** No tool parameter is copied to HTTP headers: Accipiter does not use `x-mcp-header`.

## MCP-4 Results

- **MCP-4.1.** Every result carries `resultType = "complete"`.
- **MCP-4.2.** The result goes in `structuredContent`, conforming to the `outputSchema` of the tool, and is repeated in `content` as a single text block with the same JSON, in the canonical form of RFC 8785.
- **MCP-4.3.** **Inline result.** The tool `query` returns the rows in `structuredContent` only if the complete result exceeds neither 500 rows nor 256 KiB **[Default]**. The bytes are those of the member `rows` in the form of RFC 8785, counted once. The columns and the receipt go with the rows.
- **MCP-4.4.** **Large result.** If it exceeds that size, NO row is delivered (REC-1.4: never a truncated result). Inside the core, a `query` of this door has `result_format = "arrow"`, and is recorded so: the 10 000 rows of the `json` format (REC-2.8) do not apply. It is read to its end without keeping it, within the limits of its lane, and what is returned is `inline = false`, the number of rows, the columns, the receipt of the whole result, and `result_ref`. The agent can then narrow its question or summarize it with another query. In 0.10.0 `result_ref` is `null`; from 0.11.0, with the stored results of the jobs (JOB-3), it is the reference that collects the complete result through the API door.
- **MCP-4.5.** (0.11.0) The reference of MCP-4.4 is an identifier, not an address with secrets: collecting the result through the API requires a token of the same user, and passes through JOB-3. With `[jobs]`, the result of a `query` that is not delivered inline is stored while it is read, as that of a job of kind `query` already `succeeded`, whose identifier is the `request_id`, and `result_ref` is that identifier. It is collected with `GET /v1/jobs/{id}/result`, in `arrow`, whatever its rows. The query does not need `accipiter:background`. Without `[jobs]`, or if it cannot be stored (JOB-1.4), `result_ref` is `null` and the rest of the answer does not change.
- **MCP-4.6.** Values follow the table of the `json` format (`contracts/result.md`): decimals and large integers as strings.

## MCP-5 Protection against hidden instructions in data

- **MCP-5.1.** Every text that comes from the model (labels, descriptions, `ai_context`) or from the data (values) is delivered **only** as the value of a field of `structuredContent` whose schema declares it as data. Accipiter MUST NOT insert it into explanatory texts, tool descriptions or error messages.
- **MCP-5.1a.** `ai_context` is delivered as in the catalog: its `value` with the mark `trust: "untrusted_model_content"` of Menura, without its `source` and without interpreting it (DIS-10.1a).
- **MCP-5.2.** Accipiter writes no prose in its results. The text block is the JSON of MCP-4.2, with no added sentences.
- **MCP-5.3.** Each `outputSchema` marks the fields of external origin with the property `x-accipiter-origin`, with the value `model` or `data`, so that the client can treat them as untrusted content.
- **MCP-5.4.** Error messages are fixed texts per code (ERR-1.5), those of JSON-RPC errors included, whose texts are in the table below. They repeat neither the text the agent sent nor data values. The exceptions are `requested` of MCP-2.2a and what Menura writes: the message and the diagnostics of an error of Menura go unchanged (REC-6.4, REC-6.4a), only inside `structuredContent` and its text block, in fields marked with the origin `model` (MCP-5.3). An error of the arguments carries in `data` only `location`, a JSON Pointer that stops at the last member the schema declares.

  | Code | `message` |
  |---|---|
  | `-32700` | `Parse error` |
  | `-32600` | `Invalid Request` |
  | `-32601` | `Method not found` |
  | `-32602` | `Invalid params` |
  | `-32020` | `Header mismatch` |
  | `-32022` | `Unsupported protocol version` |

- **MCP-5.5.** Control characters in texts of the model or of the data are delivered escaped according to JSON; Accipiter interprets no format inside them.

## MCP-6 Errors

- **MCP-6.1.** A failure of the request path (invalid question, limit, timeout, data store unavailable) is returned as a result with `isError: true` and the `accipiter.error` document in `structuredContent`. It is repeated in `content` as in MCP-4.2. The `outputSchema` of a tool describes its results without `isError`. The agent can therefore read the code and correct.
- **MCP-6.2.** A malformed request, an unknown tool or an argument that does not meet the schema is returned as a JSON-RPC error, according to the protocol and to MCP-2.2a. An argument that meets the schema and that the function does not accept is a failure of MCP-6.1.
- **MCP-6.3.** Identity and scope failures are returned in HTTP (401, 403), before any tool runs. The 401 has no `scope` parameter, because it answers before the body is read; the 403 names every scope of the tool (IDN-11.5). A tool that exists and is not in the list of that token (MCP-3.2) answers this 403.
- **MCP-6.4.** The codes of Accipiter do not use the range of JSON-RPC codes reserved to the MCP specification (`-32020` to `-32099`).

## MCP-7 Long queries and cancellation

- **MCP-7.1.** The guaranteed way is explicit tools: `start_query` creates a background job (it requires `accipiter:background`) and returns its identifier; `get_status` reports the status and the progress; `get_result` delivers the result as in MCP-4.3 and MCP-4.4; `cancel` cancels it. `start_query` takes the arguments of `query` and answers `{"job"}`, as do `get_status`, `cancel` and `start_export`. `get_status` takes `job_id` and `wait_seconds`, 0 to 30, 0 when absent, with the meaning of JOB-2.5. A `get_result` whose result is not inline has the `job_id` as its `result_ref`. An unknown `job_id`, or one of another user, answers `ACC_JOB_NOT_FOUND`. `ACC_MCP_RESULT_REF_NOT_FOUND` is published and never emitted (ERR-1.4).
- **MCP-7.2.** **Progress.** A `tools/call` of `query`, `field_values` or `search_values` that carries `progressToken` in `_meta`, from a client whose `Accept` admits `text/event-stream`, answers with a stream of events: every 5 seconds **[Default]** one `notifications/progress` with that token and `progress`, the whole seconds since the request arrived, without `total` or `message`, and at the end the JSON-RPC response, which closes the stream. The stream begins with the first notification: a request that ends before answers as MCP-2.1a. It carries `X-Accel-Buffering: no`.
- **MCP-7.3.** Closing the connection or the response stream of a request is equivalent to cancelling it: Accipiter cancels the query (REC-12.1) and MUST NOT send anything more for that request. Streams are not resumed.
- **MCP-7.4.** The official tasks extension (`io.modelcontextprotocol/tasks`: `tasks/get`, `tasks/update`, `tasks/cancel`) is not offered in the MVP **[Default]**. Its adoption is voluntary for client and server, its cancellation is cooperative, and the tools of MCP-7.1 cover the same with a behavior Accipiter controls. It is re-evaluated when the common clients use it.
- **MCP-7.5.** Export: the tool `start_export` creates the job (it requires `accipiter:export`) and returns an identifier. The file is downloaded through the API door, with a token.

## Fields, configuration and codes

```toml
[doors.mcp]                           # from 0.10.0
enabled = true                        # false by default
resource = "https://accipiter.company.example:8444/mcp"   # mandatory (MCP-2.4a)
listen = "0.0.0.0:8444"               # or listen_address and listen_port (ADM-10.7)
allowed_origins = []
inline_max_rows = 500
inline_max_bytes = "256KB"
tools_ttl_seconds = 3600

[doors.mcp.tls]                       # optional: without it, that of the API door
mode = "direct"
certificate = "/etc/accipiter/tls/mcp.pem"
private_key = "secret:accipiter_mcp_tls_key"
```

Ranges, out of which a value is `value not allowed`: `inline_max_rows` 1 to 10 000; `inline_max_bytes`
1 KiB to 8 MiB; `tools_ttl_seconds` 0 to 86 400. `allowed_origins` has the form of
`doors.api.allowed_origins`. With `enabled = true`, `resource` and the address to listen are `required`; two
doors with the same address and port are `value not allowed`.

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
| 12 | A result of 20 000 rows | `inline = false`, `rows` null, `row_count` 20 000 and the receipt of the whole result | MCP-4.4 |
| 13 | From 0.11.0: a `result_ref` collected by another user in the API | 404 | MCP-4.5 |
| 14 | A question Menura rejects | `isError: true` with the Menura code | MCP-6.1 |
| 15 | Any result | `resultType = "complete"`; never `input_required` | MCP-1.3, MCP-4.1 |
| 16 | The `structuredContent` of each tool, without `isError` | Meets its `outputSchema` | MCP-4.2 |
| 17 | An internal employee through MCP | Lane `agents` | MCP-1.4 |
| 18 | An agent in a loop | Braked by the limits of its lane and its quota | LIM-4 |
| 19 | The response is cut during `query` | The query is cancelled in the data store | MCP-7.3 |
| 20 | From 0.11.0: `start_query` without `accipiter:background` | 403 | MCP-7.1 |
| 21 | An error message for an argument with malicious text | Does not repeat that text | MCP-5.4 |
| 22 | The door turned off | The port does not listen | MCP-1.5 |
| 23 | A request with `Origin: https://attacker.example` | 403 | MCP-2.5 |
| 24 | `GET /mcp` | 405 | MCP-2.2 |
| 25 | `Mcp-Method` is missing | 400, `-32020` | MCP-2.2 |
| 26 | A token for `identity.resource` at this door, and one for `doors.mcp.resource` at the API door | 401 in both; the audit log says `ACC_IDN_AUDIENCE_MISMATCH` | MCP-2.4b |
| 27 | The two metadata addresses, without a token | The same document, with `resource` equal to `doors.mcp.resource` | MCP-2.4a |
| 28 | `_meta` without `clientInfo`; without `clientCapabilities` | Served; 400 `-32602` | MCP-2.2a |
| 29 | An unknown version in the header and in the body; only in the body | 400 `-32022` with both members of `data`; 400 `-32020` | MCP-2.2a |
| 30 | `initialize`, `ping`, `resources/list` | 404, `-32601` | MCP-2.2a |
| 31 | A notification; a batch of two requests | 202 without a body; 400 `-32600` | MCP-2.1a |
| 32 | `query` without `accipiter:query` | 403, whose `scope` is `accipiter:query` | MCP-6.3 |
| 33 | A `query` of 12 seconds with `progressToken` | Two notifications, then the response | MCP-7.2 |
| 34 | The door turned on without `resource`; with that of `identity.resource` | `required`; `value not allowed` | MCP-2.4a |
| 35 | The preflight of an origin of the list, and of another | 204 with the headers; 403 | MCP-2.5 |
| 36 | A 401, an unknown method, an answered `tools/list` and a `query` | A record without action; the same; none; those of `query` | MCP-2.2b |
| 37 | Failures of tokens at both doors from one origin | They add up in one brake | MCP-2.2b |

## Open verification

- MCP-2.4a: that the common MCP clients read the metadata from the address of `WWW-Authenticate`.
