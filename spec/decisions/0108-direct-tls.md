# 0108 — Direct TLS of the API door

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-14. **Status:** accepted.

## Context

ADM-2.9 makes `doors.api.tls.mode = "direct"` available from 0.3.0, once the secrets store
exists, but `main` still reports it as `not yet available`. The review of the installation guide
(pull request #252) found the gap. The door already terminates TLS 1.3 with a certificate chain
and a private key (API-2.1). Only the configuration and the start-up are missing. The
specification did not say which keys `direct` needs, what format the private key secret has, or
what `serve` prints when the certificate cannot be used.

## Decision

- ADM-2.9: with `direct`, `doors.api.tls.certificate` and `doors.api.tls.private_key` are
  required; with `upstream` they are not read.
- OPS-4.1a: the TLS private key secret is one PEM private key that matches its certificate. A
  secret that is not one is `ACC_OPS_SECRET_INVALID`.
- API-2.2: a certificate file that cannot be read or holds no PEM certificate, or a key that does
  not match it, prints `ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls` and exits
  1, naming no path and no content, like the other start-up failures of `serve`.
- The gap is closed in 0.4.0. It is a defect of 0.3.x and adds no new rule.

## Consequences

ADM-2.9, API-2.2 and OPS-4.1a change. The installation guide can then show both modes.
