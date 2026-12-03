# 0068 — `opentelemetry-http` for the OTLP client

**Decided by:** Specification author (technical decision, FLU-11.1), approved by the maintainer when merged. **Date:** 2026-12-02. **Status:** accepted.

## Context

Decision 0067 has `opentelemetry-otlp` export through Accipiter's `hyper` client. In 0.32 a
caller's client is accepted only as an `opentelemetry_http::HttpClient`, a trait that
`opentelemetry-otlp` does not re-export (#112). The crate is already in the dependency tree
through `http-proto`; it comes from the same OpenTelemetry project, under Apache-2.0.

## Decision

| Rule | Change |
|---|---|
| TEC-2 table | `opentelemetry-http` 0.32 joins the observability row, only for its `HttpClient` trait, without default features |

## Consequences

The observability issue adds it to the approved list of `deny.toml`. No new crate enters the tree.
