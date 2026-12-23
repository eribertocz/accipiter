# 0124 — How the discover functions of 0.7.0 are asked and answered

**Decided by:** Specification author (technical, FLU-11.3), 2026-12-22. **Status:** accepted.

## Context

The rules of `behavior/discover/` said what each function does, not its request, its answer or
its order. Read against Menura 1.6.2 (model description contract 1.5.0, `query.md`,
`E0/expressions.md`, `extensions/business.md`) and the Mergus manifest contract (MG-REQ-0259).

## Decision

- Every function has one request and one answer, written in its file: DIS-2.4a, DIS-3.1a, DIS-3.2a,
  DIS-4.5a, DIS-5.3a, DIS-6.1a, DIS-7.1a, DIS-8.1a, DIS-8.3a, DIS-9.4a.
- The catalog version covers the language, since the texts change with it (DIS-2.2a), and the
  answer carries `Vary: Accept-Language`.
- The search is a comparison of words with fixed classes and places (DIS-4.2a, DIS-4.2b), with no
  score of an engine, so that two replicas give the same order.
- The order by usage takes the 30 whole days that ended (DIS-4.4a): counting the current day would
  move the results between two pages. Each replica counts what it serves and shares names and
  counts in the work place. Reading the audit log for it would load years of records, need a record
  of each reading, and let two replicas disagree. The cursor names the table that ordered it.
- "Values of a field" says whether there *may* be more. Asking for one row more and dropping it
  would deliver a result other than the one its receipt signs.
- The text narrowing uses `CONTAINS`, because `LIKE` in Menura has no escape character.
- Each list of the search by value is a request of its own, so every value shown has a receipt.
- Explain compiles only with the identity that asks. Explaining the request of another person
  would need their security context, which the audit log does not deliver in clear.

- The position of an element in the model never leaves (DIS-10.1a): it counts the hidden ones.
- Ambiguous paths come only in "what can be combined", at most 100: their number can grow with the
  square of the datasets, which a page of the catalog cannot bound.
- A model is loaded once for each catalog schema and shared by every request (DIS-2.5a). Loading
  one of 1,000 metrics took 0.4 seconds in the review, more than the target of a page.
- A field that stops being searchable by value never stops the start (DIS-9.2a): a label written in
  Mergus must not take the service down at the next restart.
- The answers of Discover are open objects, so that a later version can add a field (CON-1.4).

## Review before the implementation

On 2026-12-23 three readers without context reviewed these rules: gaps, security, and scale with
the truth about Menura and Mergus. Their findings are corrected here and in the issues of 0.7.0.
One was a defect already served: the names of the metrics and fields in the audit log and in the
receipts (#485, fixed in 0.6.0).

## Consequences

`accipiter.catalog` was never served, so its version stays 1.0.0 with the shape of Menura
(`type` as an object, `business` without change). `accipiter.result` moves to 1.1.0 with
`may_have_more`. The operations of Discover become `x-accipiter-since: 0.7.0`, as RDM-2 says; the
description said 0.8.0. The routes change with the implementation, so the check `openapi` is red
on the specification alone.

## Rejected

- Removing from "news" the name of an element that was restricted: the user could see it while the
  previous model was active, and a removal without a name helps nobody (DIS-8.4).
- A full-text index: a second copy of the model that could show what `describe` hides (DIS-1.1).
- Telling the user how many results exist beyond the page: a count is information (DIS-1.2).

## Rules

DIS-2 to DIS-10, API-7.1.
