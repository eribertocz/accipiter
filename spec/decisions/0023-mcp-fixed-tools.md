# 0023 — MCP: tools only, fixed list

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Tools generated from the model would carry model text into tool descriptions, an injection path, and an unbounded list.

## Options considered

- **Chosen:** A fixed list of tools defined in the specification; no resources or prompts; no tasks extension in the MVP.
- Discarded: One tool per metric.
- Discarded: Resources and prompts.
- Discarded: The tasks extension in the MVP.

## Decision

A fixed list of tools defined in the specification; no resources or prompts; no tasks extension in the MVP.

## Consequences

The agent discovers metrics through the catalog tools.

## Rules affected

MCP-3.1, MCP-7.4.
