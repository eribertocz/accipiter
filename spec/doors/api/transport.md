# API door: transport, security and health

## Purpose

The rules every HTTP request to Accipiter meets before it becomes a request of the core:
versioning, encryption, headers, browsers, and the two health checks.

## Depends on

[`query.md`](query.md), [`endpoints.md`](endpoints.md), [`../../behavior/request-path.md`](../../behavior/request-path.md) (REC-1.2), [`../../behavior/identity/token-validation.md`](../../behavior/identity/token-validation.md) (IDN-1.5, IDN-1.6), [`../../behavior/errors.md`](../../behavior/errors.md) (ERR-3.1), [`../../behavior/admin/models.md`](../../behavior/admin/models.md) (ADM-3.10).

Standards the API door relies on:

| Standard | For |
|---|---|
| HTTP (RFC 9110), HTTP/2 (RFC 9113), TLS 1.3 (RFC 8446) | Transport |
| Arrow IPC streaming format, media type `application/vnd.apache.arrow.stream` | Columnar results |
| RFC 9457 | Errors (ERR-3.1) |
| RFC 6750, RFC 9728 | Token and resource metadata (`behavior/identity/`) |
| OpenAPI 3.1 | Description of the API |
| W3C Trace Context | `traceparent` |

## API-1 Principles

- **API-1.1.** The API door only translates: it turns each HTTP request into an internal request and each internal result into an HTTP response (REC-1.2). It holds no query, permission or cache logic: it depends only on `core` and `contracts` (ENG-2.3), and every `ACC_` code it answers is a code of this folder, a code the core returned for that request, or one of the codes that the rule of a function gives to a request the door cannot turn into an internal one: `ACC_REC_REQUEST_TOO_LARGE`, `ACC_AUD_SEARCH_INVALID`, `ACC_AUD_RANGE_REQUIRED`, `ACC_ADM_MODEL_REQUEST_INVALID`, `ACC_IDN_DEV_REQUEST_INVALID`, `ACC_DIS_REQUEST_INVALID`, `ACC_DIS_SEARCH_TOO_LONG` and `ACC_CCH_PURGE_INVALID`.
- **API-1.2.** Every path is under `/v1/`, except `/.well-known/…`, `/healthz`, `/readyz` and, in development mode only, `/dev/token` (IDN-12.7), which is not part of the API description. Within `/v1`, a change MUST NOT break an existing client: only paths, optional input fields and output fields are added. An incompatible change requires `/v2`. An operation whose `x-accipiter-since`, in the description before the change, is later than the `version` of the workspace `Cargo.toml` before the change (the last released version) has no existing client: until it is released, its inputs and outputs MAY change.
- **API-1.3.** Every response carries the header `Accipiter-Request-Id` with the `request_id`. If the `request_id` cannot be generated (the randomness or the clock fails), the response is 500 without a body and without that header.
- **API-1.4.** The door can be turned off by configuration. Turned off, Accipiter does not listen on its port.

## API-2 Transport and security

- **API-2.1.** The connection MUST be encrypted, except on one computer (API-2.2a). Accipiter offers TLS 1.3 and MUST NOT accept earlier versions **[Default]**. It supports HTTP/2 and HTTP/1.1.
- **API-2.2.** If equipment in front of Accipiter terminates TLS, the configuration MUST declare it (`tls.mode = "upstream"`), and Accipiter MUST listen only on the interface indicated. There is no implicit unencrypted mode. Before 0.3.0, which brings the secrets store, `tls.mode = "direct"` is a configuration problem with the message `not yet available` (ADM-2.12): its private key is a secret reference (ADM-2.2) that cannot be read yet. In 0.2.0, `accipiter serve` therefore runs in `upstream` mode, or in development mode, which listens only on the local interface (IDN-12.4). Once listening, `serve` writes nothing on standard output; if the door cannot listen, it prints `ACC_INTERNAL: cannot listen on doors.api.listen` on standard output, with no address and no system message, and exits 1. **From 0.3.0**, with `tls.mode = "direct"`, `serve` reads the certificate chain from the file `tls.certificate` (one or more PEM certificates, the server certificate first) and the private key from the secret `tls.private_key` (OPS-4.1a). A certificate file that cannot be read or holds no PEM certificate, or a key that does not match the certificate, prints `ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls` and exits 1, naming no path and no content. A private key that is not one PEM private key is `ACC_OPS_SECRET_INVALID` (OPS-4.1a), and a secret that cannot be read follows OPS-4.1. The other start-up failures print, the same way, `ACC_INTERNAL: cannot read the certificate authorities`, `ACC_INTERNAL: the randomness failed` or `ACC_INTERNAL: cannot start the runtime`. If the stop signal cannot be awaited, it prints `ACC_INTERNAL: cannot wait for the stop signal` and exits 1; if the door stops by itself, `ACC_INTERNAL: the door stopped`, and exits 1. Stopped by the signal, it exits 0. `doors.api.enabled` is `false` unless configured (API-1.4).
- **API-2.2a.** **Plain HTTP on one computer.** An installation whose clients and issuers are all on the computer of Accipiter MAY work without certificates and outside development mode. It asks for it with its own address: `identity.resource` is `http://localhost:<port>`, with an optional path, where `<port>` is the port of this door, written also when it is 80. No other `http://` address is accepted. The door then answers without encryption, `resource` and `resource_metadata` (IDN-11.2) carry that address, and the proof of IDN-10.3 is compared with it. The start stops with a configuration problem (ADM-2.11) unless every door turned on listens on a loopback address (`127.0.0.0/8` or `::1`) and `[doors.api.tls]` is absent. At each start, one line of level `warn` says `plain HTTP on this computer only: no other computer can connect`. In development mode it does not apply: `identity.resource` stays an HTTPS address (IDN-12.4).
- **API-2.3.** The token goes in `Authorization: Bearer` (IDN-1.5). The session ticket goes in the header `Accipiter-Session` or in the field `session` of the body; never in the URL.
- **API-2.3a.** **Ticket in two places.** A request that carries the header `Accipiter-Session` and also a member `session` in its body, equal or not, is rejected with `ACC_REC_REQUEST_MALFORMED` on `/session`, as a failure of the form of `session` (REC-2.3 step 5). A header `Accipiter-Session` repeated is rejected with `ACC_REC_REQUEST_MALFORMED`, `location` `""`. A header `Accipiter-Session` that is present and empty, or whose value is not a ticket, answers `ACC_SES_TICKET_INVALID` (SES-2.6): it is never read as no ticket, which would answer with other data than the session has. The routes under `/v1/sessions/current` read the header only (SES-5.7).
- **API-2.4.** No data of the request that may be sensitive goes in the URL or its query string: filters, search texts, tickets and receipts go in the body or in headers. Searching and requesting values therefore use `POST`.
- **API-2.5.** An unknown parameter in the query string is rejected (`ACC_API_UNKNOWN_PARAMETER`). A parameter is known when the API description declares it for the operation. The route table of the door lists the declared query parameters of each operation, and the `openapi` check compares them with the description, as it does for the scopes. On `/healthz` and `/readyz` the rejection is the status code 400 without a body (API-9.3); everywhere else it carries the problem body.
- **API-2.6.** **Browsers.** Accipiter answers requests from another origin only if the origin is in `api.allowed_origins`. The list accepts no wildcards. Responses never allow browser credentials (`Access-Control-Allow-Credentials` is not sent), because Accipiter does not use cookies (IDN-1.6). To an allowed origin, a preflight answers 204 with `Access-Control-Allow-Origin` (that origin), `Access-Control-Allow-Methods` (the methods of the path), `Access-Control-Allow-Headers: Authorization, Content-Type, DPoP, Accipiter-Session, If-None-Match`, `Access-Control-Max-Age: 600` **[Default]**, and every response carries `Access-Control-Expose-Headers: Accipiter-Request-Id, Content-Language, ETag`. A preflight without a token is answered; it carries no data. `Access-Control-Allow-Origin` and `Access-Control-Expose-Headers` are sent only to an allowed origin. A preflight (`OPTIONS` with `Access-Control-Request-Method`) from an origin that is not allowed answers 403 `ACC_API_ORIGIN_NOT_ALLOWED`, with no `Access-Control-*` header. Any other request from such an origin is processed as usual, with no `Access-Control-*` header, so the browser does not let the page read it. A preflight from an allowed origin to a path outside the route table answers 204 without `Access-Control-Allow-Methods`. From 0.11.0, `Access-Control-Allow-Headers` also names `Idempotency-Key` and `Prefer`, and `Access-Control-Expose-Headers` also names `Accipiter-Total-Rows`, `Accipiter-Total-Pages`, `Location` and `Preference-Applied`.
- **API-2.7.** Every response with data or with information about the model carries `Cache-Control: no-store`. In 0.2.0, which has no response with data, every response carries it: the metadata, the health checks and every error included. Every response carries `X-Content-Type-Options: nosniff`.
- **API-2.8.** The body of a request MUST be `application/json` in UTF-8. Another type is rejected with 415 (`ACC_API_UNSUPPORTED_MEDIA_TYPE`); on the health checks, 415 without a body (API-9.3). A body over the limit of REC-2.5 answers `ACC_REC_REQUEST_TOO_LARGE` on every path, after the token where the path requires one, also when the function takes no body; on the health checks, 413 without a body (API-9.3). A body that cannot be read has no answer (API-2.12).
- **API-2.9.** A nonexistent path answers 404 (`ACC_API_NOT_FOUND`) and an unsupported method 405 (`ACC_API_METHOD_NOT_ALLOWED`), both **after** the token is validated: without a valid token, every path under `/v1/` answers 401. A 405 carries `Allow` with the methods of the path (RFC 9110), and its `WWW-Authenticate`, if any, has no `scope` parameter. The paths that IDN-1.1 exempts from the token are exempt only for `GET`; any other method on them requires a token and then answers 405.
- **API-2.10.** **Network origin.** With `tls.mode = "upstream"`, `tls.forwarded_for_header` MAY name the header in which the equipment in front writes the address of the client; the last address of that header is the network origin (IDN-11.7). In any other case, and when that header is missing or its last element is not an IP address, the origin is the address of the connection.
- **API-2.11.** **Functions of later versions.** For a route whose version is later than the running one (RDM-4.1), the door validates the token, then requires every scope that the API description lists for the operation (IDN-6.6, IDN-11.5), and only then answers 501 with `ACC_NOT_YET_AVAILABLE`, naming the operation and its version. The checks of such a route run in this order, and the first one that fails answers: the brake (IDN-11.7), token location (IDN-1.5), token (IDN-11.3, IDN-11.4), media type of the body (API-2.8), query parameters (API-2.5), scopes (IDN-11.5), then 501. The error document of the 501 carries two additional members (`contracts/error.md`): `operation`, the `operationId` of the API description (for example `query`), and `available_in`, the version that adds it (for example `"0.3.0"`).
- **API-2.12.** **Connections.** From 0.4.0 the door holds at most 4096 open connections **[Default]**; while it holds that many, it accepts no new connection until one closes. A connection is closed without a response when its TLS handshake is not finished within 10 seconds, when the headers of its first request are not complete within 10 seconds of the start of the connection, when, after a response and while it answers no other request, the headers of a new request are not complete within 60 seconds, when the body of a request is not complete within 30 seconds of the end of its headers **[Default]**, or, from 0.10.0, when that body cannot be read: the client ends its side before the length it announced, or breaks the form of the transfer (decision 0135). On HTTP/2, a body that breaks off because the client cancels its stream gives up that stream only. These limits are the same on HTTP/1.1 and HTTP/2. An idle connection costs no more than a slow one: both are bounded by the same limits and by the number of connections. A request whose connection is closed this way is not processed and receives no request identifier. A failure to accept a connection (for example when the process has no file descriptor left) does not stop the door: it accepts again after a pause of 100 milliseconds **[Default]**, so such failures never keep a processor busy. From 0.6.0, when the door answers an HTTP/1.1 request without having read its whole body (REC-2.5, ADM-3.1a), it ends its own side after the answer and then reads and discards what the client still sends, neither kept nor processed, so that the client receives the answer; it closes when the client ends its side, after 5 seconds or 16 MiB **[Default]**, or when the door stops, whichever comes first. Over HTTP/2 only the stream ends.

## API-9 Health

- **API-9.1.** `GET /healthz` answers 200 if the main process is alive. It checks no dependencies.
- **API-9.2.** `GET /readyz` answers 200 only if the replica can serve requests: audit log available, signing keys available, durable storage available and, if the replica is not draining, at least one worker process ready. Otherwise, 503. The dependencies are checked in the background every 5 seconds **[Default]**; `/readyz` answers from the last check and never calls a dependency itself.
- **API-9.2a.** The lack of an active model or of an adopted publication does **not** fail `/readyz`: in that case the replica stays reachable to be administered (registering and activating a model, ADM-3.10), and data requests receive `ACC_REC_NO_ACTIVE_MODEL` or `ACC_REC_NO_DATA_PUBLICATION`. If `/readyz` depended on the model, a load balancer would leave a first installation with no way to receive its first model.
- **API-9.2b.** **Before 0.3.0** none of the dependencies of API-9.2 exists: `/readyz` answers 200 whenever `/healthz` does.
- **API-9.3.** Neither returns detail: only the status code. The detail is for `accipiter:operate` at `GET /v1/admin/status`.

## Fields, configuration and codes

```toml
[doors.api]
enabled = true
listen = "0.0.0.0:8443"
listen_address = "0.0.0.0"            # with listen_port, instead of listen (ADM-10.7)
listen_port = 8443
allowed_origins = ["https://ceyx.company.example"]
buffer_before_first_byte = "8MB"      # from 0.11.0 (API-3.5)
batch_max_requests = 50               # from 0.11.0
batch_result_ttl_seconds = 300        # from 0.11.0
request_status_ttl_seconds = 900      # from 0.11.0

[doors.api.tls]
mode = "direct"                       # direct | upstream
forwarded_for_header = "X-Forwarded-For"   # used only with mode = "upstream" (API-2.10)
certificate = "/etc/accipiter/tls/cert.pem"
private_key = "secret:accipiter_tls_key"
```

| Code | Rule | Class |
|---|---|---|
| `ACC_API_UNKNOWN_PARAMETER` | API-2.5 | `invalid_request` |
| `ACC_API_UNSUPPORTED_MEDIA_TYPE` | API-2.8 | `invalid_request` (415) |
| `ACC_API_ORIGIN_NOT_ALLOWED` | API-2.6 | `forbidden` |
| `ACC_API_NOT_FOUND` | API-2.9 | `not_found` |
| `ACC_API_METHOD_NOT_ALLOWED` | API-2.9 | `invalid_request` (405) |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A connection with TLS 1.2 | Rejected | API-2.1 |
| 2 | An unencrypted connection with `tls.mode = "direct"` | Rejected | API-2.2 |
| 2a | `identity.resource = "http://localhost:8443"`, `doors.api.listen = "127.0.0.1:8443"` and an issuer at `http://localhost:8445` | Starts, writes the line of level `warn` and answers a query with a token of that issuer | API-2.2a, IDN-2.4c |
| 2b | The same with `doors.api.listen = "0.0.0.0:8443"` | Accipiter does not start: `plain HTTP listens only on the local interface` | API-2.2a |
| 2c | `identity.resource` with `http://` and `127.0.0.1`, the name of the computer, no port, or another port | Accipiter does not start: `HTTPS required` | API-2.2a |
| 2d | Plain HTTP on one computer with a section `[doors.api.tls]` | Accipiter does not start: `value not allowed` | API-2.2a |
| 3 | A nonexistent path with no token | 401, not 404 | API-2.9 |
| 4 | A session ticket in the query string | Rejected | API-2.3, API-2.5 |
| 4a | The same ticket in `Accipiter-Session` and in the body `session` | `ACC_REC_REQUEST_MALFORMED` on `/session` | API-2.3a |
| 5 | A request from a web origin that is not allowed | No cross-origin permission headers | API-2.6 |
| 6 | A configuration with `allowed_origins = ["*"]` | Accipiter does not start | API-2.6 |
| 7 | A `text/plain` body | 415 | API-2.8 |
| 8 | Any response | Carries `Accipiter-Request-Id` | API-1.3 |
| 9 | A response with data (in 0.2.0: any response) | Carries `Cache-Control: no-store` | API-2.7 |
| 10 | A large 64-bit integer in `json` | Text, without loss | `contracts/result.md` |
| 11 | The audit log is down | `/readyz` 503; `/healthz` 200 | API-9 |
| 12 | A new installation, with no model | `/readyz` 200; registering a model works; a query receives `ACC_REC_NO_ACTIVE_MODEL` | API-9.2a |
| 13 | `/readyz` with no token | Only the status code, no detail | API-9.3 |
| 14 | The door turned off | The port does not listen | API-1.4 |
| 15 | A client that opens a TCP connection and sends nothing | Closed after 10 seconds, with no response | API-2.12 |
| 16 | A client that sends headers one byte at a time and never completes them | Closed 10 seconds after the start of the connection | API-2.12 |
| 17 | A body announced with `Content-Length: 1000` of which 10 bytes arrive | Closed 30 seconds after the end of the headers; the request is not processed | API-2.12 |
| 18 | 4096 open connections and a new one | The new one is accepted only when one of the others closes; requests on the open connections are answered | API-2.12 |
| 19 | The accept of a connection fails | The door keeps serving; it accepts again after 100 milliseconds | API-2.12 |
| 20 | After a response, a connection stays silent for 59 seconds, then sends a request | The request is answered | API-2.12 |
| 21 | After a response, a connection stays silent for 60 seconds | Closed, with no response | API-2.12 |
| 22 | After a response, a connection sends headers one byte at a time and never completes them | Closed 60 seconds after the response | API-2.12 |
| 23 | A client that writes a whole body of 30 MiB to the registration of a model, and only then reads | It receives status 413 with `ACC_REC_REQUEST_TOO_LARGE` | API-2.12 |
| 24 | A client that receives a refusal and never stops sending | Closed after 5 seconds or 16 MiB, whichever comes first | API-2.12 |
| 25 | A client that announces a body of 9 bytes, sends none and ends its side; one that sends a chunk whose size is not a number; each with and without a valid token | Closed at once, with no response; the request is not processed and no `ACC_INTERNAL` is counted | API-2.12 |
| 26 | A body of 1 MiB and one byte to `GET /v1/catalog` with a valid token; without a token; to `GET /healthz` | 413 `ACC_REC_REQUEST_TOO_LARGE`; 401; 413 without a body | API-2.8 |
| 27 | On HTTP/2, a client that cancels one stream in the middle of its body while another one is answered | The other stream is answered | API-2.12 |
