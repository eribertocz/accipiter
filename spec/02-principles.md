# 2. Principles

Every implementer reads this page. The principles add no behavior of their own: each one
summarizes rules written elsewhere, named in the last column.

| ID | Principle | Rule | Stated in |
|---|---|---|---|
| **PRI-1** | Exact or error | Accipiter MUST return the exact, complete result or an error with a code. Never a partial, approximate or truncated result. | REC-1.4 |
| **PRI-2** | Identity first | Nothing happens before the access token is validated: no compilation, no read, no hint that something exists. | IDN-1.2 |
| **PRI-3** | Deny by default | The absence of a rule, a scope or a setting never grants access. On doubt or failure, the request is rejected. | IDN-1.3, IDN-6.5 |
| **PRI-4** | Silence about what is hidden | What is not authorized and what does not exist answer alike. No response, error, suggestion, count or ordering reveals what the user may not see. | ERR-1.7, DIS-1.2 |
| **PRI-5** | No semantics of its own | Accipiter MUST NOT change, interpret or complete the question, the SQL or the parameters of Menura. What counts as equal is decided by Menura's cache key. | REC-1.3, CCH-1.2 |
| **PRI-6** | Values always apart | No value is ever inserted into SQL text. It always travels as a parameter bound by the engine. | EXD-5.1, EXC-3.2 |
| **PRI-7** | No trace, no answer | No data leaves without its audit record and without its signed receipt. | REC-1.5, REC-11.4 |
| **PRI-8** | What is pinned does not change | A request and a session use one model, one publication and one reference time from start to end. They are never replaced silently. | SES-1.3, REC-5.2 |
| **PRI-9** | The same result everywhere | The same question, with the same permissions and data, gives the same values and the same fingerprint through every door, replica and platform. | REC-1.1, TEC-1.6 |
| **PRI-10** | Deterministic | With the same input, the same clock and the same randomness, the output is byte-identical. Clock and randomness enter only through their interfaces. | ENG-4 |
| **PRI-11** | Thin doors, blind core | Doors only translate. The core knows no concrete component. Each sensitive thing lives in one crate. | ENG-1.4, ENG-2 |
| **PRI-12** | Secrets are never shown | Access tokens, session tickets, keys, credentials, SQL and data values never appear in errors, technical logs, traces or metrics. | ERR-1.5, OPS-5.2 |
| **PRI-13** | Nothing without a limit or an expiry | Every execution has limits. Everything stored outside the audit log has a size cap and a deletion date. | LIM-1.1, OPS-2.5 |
| **PRI-14** | The cache only accelerates | Deleting any cache never changes a result and never produces an error. | CCH-1.1 |
| **PRI-15** | What is undefined is not invented | A behavior this specification does not define is a specification defect: it is reported and decided. It is never settled in code. | ENG-6.2, FLU-7.2 |
| **PRI-16** | Standards at the edges | Inputs and outputs use open standards: OAuth 2.1, JWS, Apache Arrow, Arrow Flight SQL, MCP, OpenAPI, OpenTelemetry, RFC 9457. | TEC-3 |
| **PRI-17** | One form | Before 1.0.0, what is replaced is deleted in the same version, with all the code that existed for it. The user's data always passes to the new version. | RDM-9 |

- **PRI-0.** If a rule in another file seems to contradict a principle, that is a specification
  defect: the implementer stops and reports it (FLU-7.2).
