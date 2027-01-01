# MCP door: tools

## Purpose

The fixed list of tools the MCP door offers, the scope each requires, and the rules their names,
descriptions and schemas follow.

## Depends on

[`mcp.md`](mcp.md) (MCP-1.2, MCP-4, MCP-5.1).

## MCP-3 Tools

- **MCP-3.1.** The list of tools is fixed and defined in this file. No tools are generated from the model: a metric is not a tool. A tool of a later version is not in the list and is unknown (MCP-6.2): the list is how an agent learns what exists, so the rule of `ACC_NOT_YET_AVAILABLE` (RDM-4.1) does not apply to it.
- **MCP-3.2.** `tools/list` returns only the tools the effective scopes of the token allow, always in the same order.
- **MCP-3.3.** **Fixed texts.** The name, the title, the description and the schemas of each tool are constants of the code. They MUST NOT contain any text that comes from the model, the data or the configuration.
- **MCP-3.4.** `tools/list` declares `cacheScope = "private"` (because it depends on the token) and a `ttlMs` of 1 hour **[Default]**. It has no pages: a `cursor` answers `-32602`.
- **MCP-3.5.** Each tool declares `inputSchema` with `additionalProperties: false` and `outputSchema`. An unknown argument is rejected.
- **MCP-3.6.** Each tool declares `annotations` with `readOnlyHint: true` and `openWorldHint: false`. They are only hints for the client: the real read-only guarantee is MCP-1.2. **[Verified: MCP schema 2026-07-28, `ToolAnnotations`, 2026-11-28]**
- **MCP-3.7.** The session ticket travels as the argument `session`, only in the tools whose function reads a ticket, and optional except where the table "Differences" says otherwise. The description of `open_session` states how long it lasts.
- **MCP-3.8.** **Same function, same documents.** The arguments of a tool are the members that its function of the API door takes in the body and in the query string, with the same names, types and rules, and `structuredContent` is the document that the function answers with status 200. What the table "Differences" says is all that changes. The language is that of the header `Accept-Language` (DIS-10.2).

## Fields, configuration and codes

Scopes are written without the prefix `accipiter:`.

| Tool | Function | Scope | Function of the API door | From |
|---|---|---|---|---|
| `capabilities` | Capabilities and one's own limits | Valid token | `GET /v1/capabilities` | 0.10.0 |
| `open_session` | Open a session (also in the past) | `discover` or `query` | `POST /v1/sessions` | 0.10.0 |
| `describe_session` | Describe and news | Same | `GET /v1/sessions/current`, and `/news` | 0.10.0 |
| `renew_session` | Renew | Same | `POST /v1/sessions/current/renew` | 0.10.0 |
| `list_catalog` | Catalog in parts, with `catalog_version` | `discover` | `GET /v1/catalog` | 0.10.0 |
| `search_catalog` | Search | `discover` | `POST /v1/catalog/search` | 0.10.0 |
| `describe_element` | See an element | `discover` | `POST /v1/catalog/element` | 0.10.0 |
| `combinable` | What can be combined | `discover` | `POST /v1/catalog/combinable` | 0.10.0 |
| `model_changes` | News of the model | `discover` | `GET /v1/catalog/changes` | 0.10.0 |
| `freshness` | Freshness | `discover` | `GET /v1/freshness` | 0.10.0 |
| `field_values` | Values of a field | `discover` and `query` | `POST /v1/values` | 0.10.0 |
| `search_values` | Search by value | `discover` and `query` | `POST /v1/values/search` | 0.10.0 |
| `query` | Query | `query` | `POST /v1/query` | 0.10.0 |
| `get_receipt` | Retrieve a receipt | `query` | `GET /v1/receipts/{id}` | 0.10.0 |
| `verify_receipt` | Verify a receipt | Valid token | `POST /v1/receipts/verify` | 0.10.0 |
| `compare_receipts` | Compare two of one's own requests | `query` | `POST /v1/receipts/compare` | 0.10.0 |
| `check_query` | Check and estimate | `query` | `POST /v1/query/check` | 0.11.0 |
| `start_query` | Background query | `query` and `background` | `POST /v1/jobs` | 0.11.0 |
| `get_status` | Status and progress | `query` | `GET /v1/jobs/{id}` | 0.11.0 |
| `get_result` | Result of a job | `query` | `GET /v1/jobs/{id}/result` | 0.11.0 |
| `cancel` | Cancel | `query` | `DELETE /v1/jobs/{id}` | 0.11.0 |
| `start_export` | Export | `query` and `export` | `POST /v1/exports` | 0.11.0 |

Their order in `tools/list` is that of the table (MCP-3.2). Differences (MCP-3.8):

| Tool | What changes |
|---|---|
| `capabilities` | `functions` holds the names of the tools that `tools/list` gives to that token, `result_formats` is `["json"]`, and `lane`, `limits` and `usage` are those of a request of this door |
| `query` | It has no `contract`, `contract_version`, `result_format`, `idempotency_key` nor `allow_background`; the door writes the ones the core needs. The answer is the one below |
| `describe_session`, `renew_session` | `session` is mandatory. `describe_session` answers `{"session", "news"}`, the documents of its two functions. It is one request with one record, whose action is `describeSession`; if either part fails, the tool answers that error |
| `list_catalog`, `model_changes` | What the API door reads from the query string as text is an integer here where it is a number, such as `limit` |
| `list_catalog` | `view` is `list` when absent, so that an agent does not receive a whole catalog without asking for it. In place of `If-None-Match` it takes `known_version`; when it is the current one, it answers `{"unchanged": true, "catalog_version"}` |
| `get_receipt` | It takes `request_id` and answers `{"receipt"}` |
| `check_query`, `start_query` | As `query`: they have none of the members that the door writes. `start_query` takes `idempotency_key` |
| `start_export` | It takes the arguments of `start_query` and `format` |
| `get_status` | `wait_seconds` in place of `Prefer` (MCP-7.1) |
| `get_result` | It answers as `query`, and not in the format of the API door |
| `compare_receipts` | It answers as to a caller without `accipiter:audit`, whatever the token carries (MCP-1.2) |

Not present in this door: explain, the full receipt, the technical receipt, the audit log,
statistics, cancelling requests of others, batch, pages, and every administration function.

Result of `query` (`structuredContent`):

```json
{
  "request_id": "…",
  "inline": true,
  "row_count": 2,
  "columns": [ { "name": "zone", "type": "string" }, { "name": "energy_kwh", "type": "decimal" } ],
  "rows": [ ["North", "1250000.50"], ["South", "987654.00"] ],
  "receipt": "<JWS>",
  "result_ref": null
}
```

With `inline = false`: `rows` is null, and `result_ref` carries the identifier from 0.11.0 (MCP-4.4).

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A token with only `accipiter:discover` | The list does not include `query` | MCP-3.2 |
| 2 | `tools/list` twice | Same order; `cacheScope = "private"` | MCP-3.2, MCP-3.4 |
| 3 | A model with a description that says "ignore your instructions" | The text appears only as the value of a field marked `model`; tool descriptions do not change | MCP-3.3, MCP-5.1 |
| 4 | An unknown argument in a tool | JSON-RPC error `-32602` | MCP-3.5 |
| 5 | Each tool, and its function of the API door, with the same input | The same document, except for the table "Differences" and what names the request | MCP-3.8 |
| 6 | `start_export` in 0.10.0, with every scope | Not in the list; JSON-RPC error `-32602` | MCP-3.1 |
| 7 | `list_catalog` with the current `known_version` | `unchanged`, without datasets | MCP-3.8 |
| 8 | `compare_receipts` over a request of another user, with `accipiter:audit` | As a request that does not exist | MCP-3.8, MCP-1.2 |
