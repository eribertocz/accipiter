# 0001 — Three doors, columnar protocols only

**Decided by:** Maintainer. **Date:** 2026-11-26. **Status:** accepted.

## Context

Accipiter must serve a BI application, AI agents and analysts, and every extra protocol is a surface to secure and test.

## Options considered

- **Chosen:** Three doors: HTTP API with Arrow IPC, read-only MCP, and Arrow Flight SQL with ADBC. Only columnar protocols.
- Discarded: PostgreSQL or MySQL wire protocol.
- Discarded: JDBC and ODBC.
- Discarded: DAX, MDX, GraphQL.

## Decision

Three doors: HTTP API with Arrow IPC, read-only MCP, and Arrow Flight SQL with ADBC. Only columnar protocols.

## Consequences

Tools that speak only row-based protocols need a connector of their own, outside Accipiter.

## Rules affected

PRI, RDM-6.
