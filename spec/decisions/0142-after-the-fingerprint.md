# 0142 — What the first issues of 0.11.0 left open, and the permissions document without a date

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2027-01-02. **Status:** accepted; changes the "When" of decision 0131.

## Context

- The capabilities state the current use of the jobs (DIS-7.1), which is counted in the work place. The
  specification did not say what they answer while that place cannot be read; the question arose in #594.
- Decision 0131 placed the permissions document in the first version after Menura 1.9.0. On 2027-01-02 the
  specification session of Menura answered that 1.9.0 does not carry it and that it has no date: it is
  tentative for its 1.11.0 and waits for an approval there.
- `parquet` 60.2.0 does not write the Arrow type of `interval`, and the `INTERVAL` of Parquet holds milliseconds.
  Parquet has no unit of seconds: the crate writes such a timestamp as a plain integer, which `pyarrow` 27.0.0
  reads as an integer (observed in #597, reported in #608).

## Decision

- **Parquet:** an `interval` is refused with a stated code, and a timestamp of seconds is written in
  milliseconds (JOB-5.2b).
- **Capabilities:** for an identity that would receive the job limits, they fail with
  `ACC_OPS_STORAGE_UNAVAILABLE`. An identity without the scope, and an installation without jobs, do not
  need that reading and are answered.
- **Permissions document:** it waits for the version of Menura that publishes it, whichever it is. The rest
  of decision 0131 stays. Until then permissions are written in the model.

## Alternatives rejected

- **Answering the limits without their use, or with zeros:** the client would read that it has room, or
  would have to tell a missing member from an installation without jobs.
- **Writing an `interval` as a structure, or with the loss of Parquet:** the file would hold another type or
  another value than the result its receipt signs.

## Consequences

- DIS-7.1 states the failure. JOB-5.2b is new. RDM-5 and RDM-7 no longer name Menura 1.9.0 for the document.
