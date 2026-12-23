# API door: endpoints

## Purpose

The complete list of paths of the API, the scope each requires and the file that states its
behavior; plus the rules of the catalog version header and of the API description.

## Depends on

[`transport.md`](transport.md), [`openapi.yaml`](openapi.yaml), [`../../behavior/discover/catalog.md`](../../behavior/discover/catalog.md) (DIS-2.3, DIS-10.2), [`../../engineering/technology.md`](../../engineering/technology.md) (TEC-5.2).

## API-7 Versioned catalog

- **API-7.1.** `GET /v1/catalog` returns `ETag` with the `catalog_version`. With an equal `If-None-Match`, it answers 304 with no body (DIS-2.3). The answer carries `Vary: Accept-Language` (DIS-10.2a).
- **API-7.2.** The language is requested with `Accept-Language`, and the response states the one used in `Content-Language` (DIS-10.2).

## API-8 Description of the API

- **API-8.1.** The OpenAPI 3.1 description is written by hand, in the repository, as a contract (TEC-5.2), and served at `GET /v1/openapi.json`, with a valid token. What is served is the description converted to JSON with every `$ref` resolved within one document (bundled), built at compile time and embedded in the binary, so the same build serves the same bytes.
- **API-8.2.** An automatic check MUST fail if a path of the code is not in the description or the reverse, if an example body does not validate against its schema, or if a change breaks the compatibility of `/v1` (API-1.2).
- **API-8.3.** The JSON Schemas of every `accipiter.*` contract are published as artifacts of each release.

## Fields, configuration and codes

Scopes are written without the prefix `accipiter:`.

| Method and path | Function | Scope | Stated in |
|---|---|---|---|
| `POST /v1/query` | Query | `query` | `behavior/request-path.md` |
| `POST /v1/query/check` | Check and estimate | `query` | `behavior/jobs/check-and-estimate.md` |
| `POST /v1/batch` | Batch | `query` | `doors/api/batch.md` |
| `GET /v1/requests/{id}` | Status | `query` | `doors/api/query.md` |
| `GET /v1/requests/{id}/result` | Result of a batch | `query` | `doors/api/batch.md` |
| `DELETE /v1/requests/{id}` | Cancel | `query` | `doors/api/query.md` |
| `POST /v1/sessions` | Open (also in the past) | `query` or `discover` | `behavior/session/tickets.md` |
| `GET /v1/sessions/current` | Describe | Same | `behavior/session/tickets.md` |
| `GET /v1/sessions/current/news` | News | Same | `behavior/session/tickets.md` |
| `POST /v1/sessions/current/renew` | Renew | Same | `behavior/session/tickets.md` |
| `DELETE /v1/sessions/current` | Close | Same | `behavior/session/tickets.md` |
| `GET /v1/sessions/current/summary` | Session summary | `query` | `behavior/receipt/levels-and-functions.md` |
| `GET /v1/receipts/{id}` | Retrieve | `query` | `behavior/receipt/levels-and-functions.md` |
| `POST /v1/receipts/verify` | Verify | Valid token | `behavior/receipt/levels-and-functions.md` |
| `POST /v1/receipts/compare` | Compare | `query` or `audit` | `behavior/receipt/levels-and-functions.md` |
| `GET /v1/receipts/{id}/full` | See the full receipt | `audit` | `behavior/receipt/levels-and-functions.md` |
| `GET /v1/receipts/{id}/technical` | See the technical receipt | `operate` | `behavior/receipt/levels-and-functions.md` |
| `GET /v1/catalog` | Catalog, complete or as a list | `discover` | `behavior/discover/catalog.md` |
| `POST /v1/catalog/element` | See one element | `discover` | `behavior/discover/catalog.md` |
| `POST /v1/catalog/search` | Search | `discover` | `behavior/discover/search.md` |
| `POST /v1/catalog/combinable` | What can be combined | `discover` | `behavior/discover/catalog.md` |
| `GET /v1/catalog/changes` | News of the model | `discover` | `behavior/discover/values-and-freshness.md` |
| `POST /v1/values` | Values of a field | `discover` and `query` | `behavior/discover/values-and-freshness.md` |
| `POST /v1/values/search` | Search by value | `discover` and `query` | `behavior/discover/search.md` |
| `GET /v1/freshness` | Freshness | `discover` | `behavior/discover/values-and-freshness.md` |
| `GET /v1/capabilities` | Capabilities | Valid token | `behavior/discover/values-and-freshness.md` |
| `POST /v1/explain` | Explain | `audit` or `operate` | `behavior/discover/values-and-freshness.md` |
| `GET /v1/audit/mine` | My queries | `query` | `behavior/audit/reading-and-expiry.md` |
| `POST /v1/audit/search` | Search the audit log | `audit` | `behavior/audit/reading-and-expiry.md` |
| `POST /v1/audit/verify` | Verify integrity | `audit` | `behavior/audit/reading-and-expiry.md` |
| `GET /v1/usage` | Usage statistics | `operate` or `admin` | `behavior/audit/reading-and-expiry.md` |
| `/v1/jobs…`, `/v1/exports…`, `/v1/pages…` | Jobs | As each file states | `behavior/jobs/` |
| `/v1/admin/…` | Administer and repeat | As each file states | `behavior/admin/` |
| `GET /v1/openapi.json` | Description | Valid token | `doors/api/endpoints.md` |
| `GET /.well-known/oauth-protected-resource` | Metadata | None | `behavior/identity/responses.md` |
| `GET /.well-known/accipiter-receipt-keys` | Public keys | None | `behavior/receipt/user-receipt.md` |
| `GET /healthz`, `GET /readyz` | Health | None | `doors/api/transport.md` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | `GET /v1/catalog` with a current `If-None-Match` | 304 | API-7.1 |
| 2 | A path of the code missing from the OpenAPI description | The automatic check fails | API-8.2 |
