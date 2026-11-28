# MCP door: tools

## Purpose

The fixed list of tools the MCP door offers, the scope each requires, and the rules their names,
descriptions and schemas follow.

## Depends on

[`mcp.md`](mcp.md) (MCP-1.2, MCP-4, MCP-5.1).

## MCP-3 Tools

- **MCP-3.1.** The list of tools is fixed and defined in this file. No tools are generated from the model: a metric is not a tool.
- **MCP-3.2.** `tools/list` returns only the tools the effective scopes of the token allow, always in the same order.
- **MCP-3.3.** **Fixed texts.** The name, the title, the description and the schemas of each tool are constants of the code. They MUST NOT contain any text that comes from the model, the data or the configuration.
- **MCP-3.4.** `tools/list` declares `cacheScope = "private"` (because it depends on the token) and a `ttlMs` of 1 hour **[Default]**.
- **MCP-3.5.** Each tool declares `inputSchema` with `additionalProperties: false` and `outputSchema`. An unknown argument is rejected.
- **MCP-3.6.** Each tool declares `annotations` with `readOnlyHint: true` and `openWorldHint: false`. They are only hints for the client: the real read-only guarantee is MCP-1.2. **[Verified: MCP schema 2026-07-28, `ToolAnnotations`, 2026-11-28]**
- **MCP-3.7.** The session ticket travels as the argument `session` of each tool. The description of `open_session` states how long it lasts.

## Fields, configuration and codes

Scopes are written without the prefix `accipiter:`.

| Tool | Function | Scope |
|---|---|---|
| `capabilities` | Capabilities and one's own limits | Valid token |
| `open_session` | Open a session (also in the past) | `discover` or `query` |
| `describe_session` | Describe and news | Same |
| `renew_session` | Renew | Same |
| `list_catalog` | Catalog in parts, with `catalog_version` | `discover` |
| `search_catalog` | Search | `discover` |
| `describe_element` | See an element | `discover` |
| `combinable` | What can be combined | `discover` |
| `model_changes` | News of the model | `discover` |
| `freshness` | Freshness | `discover` |
| `field_values` | Values of a field | `discover` and `query` |
| `search_values` | Search by value | `discover` and `query` |
| `check_query` | Check and estimate | `query` |
| `query` | Query | `query` |
| `start_query` | Background query | `query` and `background` |
| `get_status` | Status and progress | `query` |
| `get_result` | Result of a job | `query` |
| `cancel` | Cancel | `query` |
| `get_receipt` | Retrieve a receipt | `query` |
| `verify_receipt` | Verify a receipt | Valid token |
| `compare_receipts` | Compare two of one's own requests | `query` |
| `start_export` | Export | `query` and `export` |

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

With `inline = false`: `rows` is null and `result_ref` carries the identifier.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A token with only `accipiter:discover` | The list does not include `query` | MCP-3.2 |
| 2 | `tools/list` twice | Same order; `cacheScope = "private"` | MCP-3.2, MCP-3.4 |
| 3 | A model with a description that says "ignore your instructions" | The text appears only as the value of a field marked `model`; tool descriptions do not change | MCP-3.3, MCP-5.1 |
| 4 | An unknown argument in a tool | JSON-RPC error `-32602` | MCP-3.5 |
