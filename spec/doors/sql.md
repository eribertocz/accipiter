# SQL door

## Purpose

The door for analysts who work from Python, R or notebooks, over Arrow Flight SQL and ADBC
drivers. Row-based protocols (PostgreSQL, MySQL, JDBC, ODBC) are not offered.

In this file, "Flight ticket" is the ticket of the Flight protocol (SQL-3.3); "session ticket"
is the one of Accipiter (`behavior/session/tickets.md`).

## Depends on

[`api/transport.md`](api/transport.md) (API-2.1, API-2.2), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-1.2, REC-2.2, REC-5.2, REC-6.4, REC-11.5, REC-12.1), [`../behavior/identity/`](../behavior/identity/token-validation.md), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.5, ERR-3), [`../behavior/discover/catalog.md`](../behavior/discover/catalog.md) (DIS-1), [`../behavior/limits/lanes-and-fairness.md`](../behavior/limits/lanes-and-fairness.md) (LIM-2.2, LIM-8), [`../behavior/audit/reading-and-expiry.md`](../behavior/audit/reading-and-expiry.md) (AUD-8.2).

**[Verified: Arrow Flight SQL specification and `arrow-flight` (Rust) documentation, 2026-11-28]**

| Fact | Consequence |
|---|---|
| A query runs in two steps: `GetFlightInfo` with the statement returns a Flight ticket, and `DoGet` with that ticket delivers the data in Arrow | SQL-3 |
| The catalog is requested with dedicated commands (`CommandGetCatalogs`, `CommandGetDbSchemas`, `CommandGetTables`, `CommandGetSqlInfo`) and arrives as Arrow data with a fixed schema | SQL-5 |
| `GetSqlInfo` includes a read-only server indicator | SQL-5.5 |
| Cancellation is the action `CancelFlightInfo`; `CancelQuery` is deprecated | SQL-6.1 |
| `PollFlightInfo` exists for long queries | SQL-6.4 |
| `FlightInfo` has a field `app_metadata` for data of the application | SQL-4 |
| The protocol defines server sessions (`SetSessionOptions`, `CloseSession`) | SQL-2.5: not used |
| The official Rust crate `arrow-flight`, with the feature `flight-sql`, offers the trait `FlightSqlService` over `tonic` | Basis of the implementation |

## SQL-1 Principles

- **SQL-1.1.** The SQL door only translates (REC-1.2). A statement received becomes an `accipiter.request` with the field `sql`, and follows the complete request path.
- **SQL-1.2.** The SQL text is handed to Menura **untouched** (REC-2.2). Accipiter MUST NOT parse it, rewrite it, or recognize statements of its own inside it. The SQL accepted is exactly the SQL form of Menura; Menura rejects everything else with its code.
- **SQL-1.3.** **Read-only.** The door accepts no write statements, data loads, transactions or Substrait plans. Those calls answer `UNIMPLEMENTED`.
- **SQL-1.4.** Not offered through this door: check and estimate, batch, pages, export, background, and every audit, operation or administration function.
- **SQL-1.5.** The lane is that of the issuer (LIM-2.2). The door can be turned off by configuration.

## SQL-2 Transport and identity

- **SQL-2.1.** Transport: gRPC over TLS 1.3, with the same rules as the API door (API-2.1, API-2.2).
- **SQL-2.2.** The token travels in the gRPC header `authorization: Bearer <token>` on **every** call, and is validated on each (`behavior/identity/`).
- **SQL-2.3.** The call `Handshake` (user and password) answers `UNIMPLEMENTED`. Accipiter accepts no passwords (IDN-1.4).
- **SQL-2.4.** Identity failures answer `UNAUTHENTICATED`; scope failures, `PERMISSION_DENIED`. The address of the resource metadata (IDN-11.1) goes in a header of the response.
- **SQL-2.5.** Accipiter does NOT implement the sessions of the protocol (`SetSessionOptions`, `GetSessionOptions`, `CloseSession`), because they depend on server state and on cookies (IDN-1.6). They answer `UNIMPLEMENTED`.
- **SQL-2.6.** The session ticket of Accipiter, the time zone and the `reference_time` travel as gRPC headers on every call: `accipiter-session`, `accipiter-time-zone`, `accipiter-reference-time`. Without `accipiter-session`, each query is pinned on its own (REC-5.2). **[Verified: ADBC Flight SQL driver, custom headers with the option `adbc.flight.sql.rpc.call_header.<name>` on the database, the connection or the statement, 2026-11-28]**
- **SQL-2.7.** Opening, describing and renewing a session are offered as custom actions (`DoAction`), and also through the API door. The session ticket is the same in the three doors.

## SQL-3 Query

- **SQL-3.1.** **First step (`GetFlightInfo` with a statement).** Accipiter runs stages 1 to 5: receive, identify, limit, pin and compile. If anything fails, it answers with the error. Otherwise, it returns a `FlightInfo` with the schema of the result and **one** Flight ticket.
- **SQL-3.2.** The schema returned is the one the result will have: names and Arrow types of the columns, in the order of the plan.
- **SQL-3.3.** **The Flight ticket.** It is opaque to the client. It is bound to the identity that requested it and to the compiled request, expires after 60 seconds **[Default]** and works once. It does not contain the SQL of Menura and does not allow deducing it. A ticket that is invalid, expired, already used or of another identity answers the same: `NOT_FOUND`.
- **SQL-3.4.** **Second step (`DoGet` with the Flight ticket).** Accipiter validates the token again, runs stages 6 to 10 and delivers the Arrow batches as they come out.
- **SQL-3.5.** The `FlightInfo` states no other locations: the data is collected from the same Accipiter.
- **SQL-3.6.** **Failure in the middle of the delivery.** The stream ends with a gRPC error status (REC-11.5). A stream that ends with an error MUST be considered invalid as a whole.
- **SQL-3.7.** **Prepared statements.** They are supported without parameters: creating one returns an identifier bound to the identity; executing it is equivalent to SQL-3.1. Binding parameters answers `UNIMPLEMENTED` with the code `ACC_SQL_PARAMETERS_NOT_SUPPORTED`, until Menura supports parameters in its SQL form (its roadmap, 1.6.0).

## SQL-4 Receipt

- **SQL-4.1.** The `request_id` of the request goes in `app_metadata` of the `FlightInfo` and in a header of the response of `DoGet`.
- **SQL-4.2.** The signed receipt goes in the trailing metadata of the response of `DoGet` (gRPC trailers), which are sent only if the stream ended successfully.
- **SQL-4.3.** In addition, the custom action `accipiter.get_receipt` returns the receipt of one's own request by its `request_id`, and the API door returns it with `GET /v1/receipts/{id}`. "My queries" (AUD-8.2) lists one's own requests with their identifiers: it is the guaranteed way for a client that cannot read metadata.
- **SQL-4.4.** The ADBC driver exposes the last `FlightInfo` of a statement (option `adbc.flight.sql.statement.exec.last_flight_info`), so the analyst obtains the `request_id` from `app_metadata`. **[Verified: ADBC Flight SQL driver documentation, 2026-11-28]** Whether the driver exposes the trailing metadata is not verified: the guaranteed way to the receipt is `accipiter.get_receipt` (SQL-4.3). **[To verify]**

## SQL-5 The model as a catalog

- **SQL-5.1.** Catalog commands require `accipiter:discover` and answer with what `describe` of Menura returns for that identity (DIS-1.1). What is not authorized does not appear (DIS-1.2).
- **SQL-5.2.** The mapping between the model and "catalogs, schemas, tables and columns" MUST reflect exactly the names the SQL form of Menura accepts: what the catalog shows as table and column is what can be written in a query. In the SQL form of Menura each dataset is the relation `<model>.<dataset>`; fields are written by their name; and a metric is requested with `AGG(metric)` (Menura QRY-5.1 and E1-4). **[Verified: Menura specification author, 2026-11-28]**
- **SQL-5.2a.** **Metrics.** In each table, the metrics the SQL form allows in that dataset (Menura QRY-5.2) are listed as columns, with a fixed comment stating that they are requested with `AGG()`. The list comes from `describe`, which in Menura 1.2.0 delivers, for each dataset, the metrics the SQL form allows in it, already filtered by authorization. Accipiter does not deduce it. **[Verified: Menura specification author, accepted for Menura 1.2.0, 2026-11-28]**
- **SQL-5.3.** The commands about primary keys, foreign keys and types return empty results with the schema the protocol fixes. The relationships of the model are not exposed as keys: Menura decides them.
- **SQL-5.4.** The descriptions of the model go in the comment field the protocol provides for tables and columns, when it exists.
- **SQL-5.5.** `GetSqlInfo` declares: name and version of Accipiter, version of Arrow, **read-only** server, no transactions, no deprecated cancellation, and the SQL capabilities that correspond to the SQL form of Menura.

## SQL-6 Cancellation and long queries

- **SQL-6.1.** The action `CancelFlightInfo` cancels one's own request in progress (LIM-8). The deprecated action `CancelQuery` answers `UNIMPLEMENTED`.
- **SQL-6.2.** If the client cancels the gRPC call or drops the connection, the request is cancelled (REC-12.1).
- **SQL-6.3.** A query through this door is bounded by the timeout of its lane. Over it, it fails with `REXE-02` (`DEADLINE_EXCEEDED`).
- **SQL-6.4.** `PollFlightInfo` is not offered in the MVP: it answers `UNIMPLEMENTED` **[Default]**. Long queries are requested through the API door as jobs.

## SQL-7 Errors

- **SQL-7.1.** Each error uses the gRPC status of the ERR-3 table. The message of the status is the fixed text of the code (ERR-1.5).
- **SQL-7.2.** The complete `accipiter.error` document goes, as JSON, in the trailer `accipiter-error-bin`.
- **SQL-7.3.** The diagnostics of Menura about the SQL are delivered with their code and their location, unchanged (REC-6.4).

## Fields, configuration and codes

| Call or command | Response |
|---|---|
| `GetFlightInfo` + `CommandStatementQuery` | SQL-3.1 |
| `GetSchema` + `CommandStatementQuery` | Schema, after stages 1 to 5 |
| `DoGet` + Flight ticket | SQL-3.4 |
| `CreatePreparedStatement`, `ClosePreparedStatement`, `CommandPreparedStatementQuery` | SQL-3.7 |
| `CommandGetCatalogs`, `CommandGetDbSchemas`, `CommandGetTables`, `CommandGetTableTypes`, `CommandGetSqlInfo` | SQL-5 |
| `CommandGetPrimaryKeys`, `CommandGetExportedKeys`, `CommandGetImportedKeys`, `CommandGetCrossReference`, `CommandGetXdbcTypeInfo` | Empty, with the schema of the protocol |
| `CancelFlightInfo` | SQL-6.1 |
| `DoAction`: `accipiter.open_session`, `accipiter.describe_session`, `accipiter.renew_session`, `accipiter.get_receipt`, `accipiter.verify_receipt` | SQL-2.7, SQL-4.3 |
| `Handshake`, `DoPut`, `DoExchange`, `PollFlightInfo`, `CancelQuery`, sessions, transactions, Substrait | `UNIMPLEMENTED` |

Mapping of the catalog (SQL-5.2):

| Flight SQL | Model |
|---|---|
| Catalog | A single one: the name of the deployment |
| Schema | The name of the model |
| Table | Each visible dataset: `<model>.<dataset>` |
| Column | Each visible field of the dataset |
| Column marked as a metric | Each metric the SQL form allows in that dataset; requested with `AGG()` |

```toml
[doors.sql]                           # from 0.14.0 (ADM-2.12)
enabled = true
listen = "0.0.0.0:8445"
ticket_ttl_seconds = 60
prepared_statement_ttl_seconds = 900
```

| Code | Rule | Class (gRPC) |
|---|---|---|
| `ACC_SQL_TICKET_INVALID` | SQL-3.3 | `not_found` (`NOT_FOUND`) |
| `ACC_SQL_PARAMETERS_NOT_SUPPORTED` | SQL-3.7 | `invalid_request` (`UNIMPLEMENTED`) |
| `ACC_SQL_NOT_SUPPORTED` | SQL-1.3, SQL-2.3, SQL-2.5 | `invalid_request` (`UNIMPLEMENTED`) |
| `ACC_SQL_HEADER_INVALID` | SQL-2.6 | `invalid_request` (`INVALID_ARGUMENT`) |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The same query through SQL and through the API (field `sql`) | Same values, same fingerprint | SQL-1.1 |
| 2 | A capture of what Menura receives | The SQL text identical to the one sent | SQL-1.2 |
| 3 | `INSERT`, `DoPut` | `UNIMPLEMENTED` or the rejection of Menura; nothing changes | SQL-1.3 |
| 4 | SQL with `JOIN` | Menura error with its code | SQL-1.2, SQL-7.3 |
| 5 | A call with no token | `UNAUTHENTICATED` | SQL-2.2 |
| 6 | `Handshake` with user and password | `UNIMPLEMENTED` | SQL-2.3 |
| 7 | `DoGet` with the token expired between the two steps | `UNAUTHENTICATED` | SQL-3.4 |
| 8 | A Flight ticket used by another identity | `NOT_FOUND`, the same as a nonexistent one | SQL-3.3 |
| 9 | A Flight ticket used twice | The second time, `NOT_FOUND` | SQL-3.3 |
| 10 | A Flight ticket used at 61 s | `NOT_FOUND` | SQL-3.3 |
| 11 | The schema of `GetFlightInfo` against that of the data | Identical | SQL-3.2 |
| 12 | Two queries with the same header `accipiter-session` while Mergus publishes | Same figures | SQL-2.6 |
| 13 | The data store fails in the middle of `DoGet` | The stream ends with a gRPC error; no receipt | SQL-3.6 |
| 14 | A correct `DoGet` | Receipt in the trailing metadata | SQL-4.2 |
| 15 | `accipiter.get_receipt` of a request of another user | `NOT_FOUND` | SQL-4.3 |
| 16 | `CommandGetTables` for a user with no access to a dataset | The dataset does not appear | SQL-5.1 |
| 17 | Querying a table the catalog shows | Works | SQL-5.2 |
| 18 | `CommandGetPrimaryKeys` | Empty, with the schema of the protocol | SQL-5.3 |
| 19 | `GetSqlInfo` | Declares read-only | SQL-5.5 |
| 20 | `CancelFlightInfo` during `DoGet` | The query is cancelled in the data store | SQL-6.1 |
| 21 | The client cuts the call | The query is cancelled | SQL-6.2 |
| 22 | A prepared statement with parameters | `ACC_SQL_PARAMETERS_NOT_SUPPORTED` | SQL-3.7 |
| 23 | A query from Python with the ADBC Flight SQL driver | Returns an Arrow table | SQL-1.1 |
| 24 | A query error | gRPC status of ERR-3 and document in `accipiter-error-bin` | SQL-7 |
| 25 | The door turned off | The port does not listen | SQL-1.5 |

## Open verification

- SQL-4.4: whether the ADBC Flight SQL driver exposes the trailing metadata of `DoGet`.
