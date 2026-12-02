# 0067 — OTLP over HTTP

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-02. **Status:** accepted.

## Context

OPS-5.1 named OTLP without its transport, and the configuration example used port 4317, which is
OTLP over gRPC. gRPC would bring `tonic` into `accipiter-program`, outside the SQL door (ENG-1.6).
Found while preparing the observability issue of 0.3.0.

## Decision

| Rule | Change |
|---|---|
| OPS-5.1 | OTLP over HTTP with protobuf bodies, to `/v1/traces`, `/v1/metrics` and `/v1/logs`; HTTPS outside development mode; nothing exported without `telemetry.otlp_endpoint` |
| Configuration | The example endpoint uses port 4318 |
| TEC-2 table | `opentelemetry-otlp` without default features, with `http-proto`, `trace`, `metrics` and `logs`; its HTTP client is Accipiter's `hyper` client |
| ENG-1.6 | The exception of `accipiter-program` also covers the OTLP export |

## Consequences

No gRPC library outside the SQL door, and one outbound HTTPS client in the program.
