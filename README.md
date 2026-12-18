# Accipiter

The semantic query service of the Ornis platform. Accipiter answers questions asked in business
terms: it identifies who asks, compiles the question with [Menura](https://github.com/eribertocz/menura),
runs the SQL on DuckDB or ClickHouse over the data [Mergus](https://github.com/eribertocz/mergus)
publishes, and returns the result with a signed receipt that states where every number comes from.

> Status: **in development**, before 1.0.0. Each released version, with its notes, is on the
> [releases page](https://github.com/eribertocz/accipiter/releases); the version in progress and the
> path to the MVP (1.0.0) are in the [roadmap](spec/roadmap.md).

## What it will offer

- One core and three doors: an HTTP API with Arrow results, a read-only MCP door for AI agents,
  and Arrow Flight SQL with ADBC for analysts.
- OAuth 2.1 and OpenID Connect only. No users, passwords or cookies of its own.
- Sessions that pin model, data publication, "today" and time zone, so a dashboard is consistent.
- A signed receipt for every result, and an audit log that detects any alteration.
- A cache that never changes an answer, lanes that keep one kind of work from delaying another,
  and background jobs, exports and pages for heavy work.

## Installation

[`docs/installation.md`](docs/installation.md) installs, checks, upgrades and removes a replica.
[`docs/verify-a-release.md`](docs/verify-a-release.md) checks a downloaded release.

## Specification

Start at [`spec/README.md`](spec/README.md). [`spec/INDEX.md`](spec/INDEX.md) locates every rule,
and [`spec/coverage/`](spec/coverage/README.md) states which rules enter each version.

## Working in this repository

Agents follow [`AGENTS.md`](AGENTS.md). Only the maintainer merges, tags and releases.

## License

Apache-2.0. See [`LICENSE`](LICENSE).
