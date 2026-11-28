# Contract: `accipiter.job`

## Purpose

The state of a job, as returned when it is created, listed or read.

## Depends on

[`README.md`](README.md) (CON-1), [`error.md`](error.md), [`../behavior/jobs/background.md`](../behavior/jobs/background.md) (JOB-2).

## Fields, configuration and codes

| Field | Required | Type | Detail |
|---|---|---|---|
| `contract`, `contract_version` | Yes | string | `accipiter.job` |
| `job_id` | Yes | string | The `request_id` of the job |
| `kind` | Yes | string | `query`, `export`, `pages` or `rehearsal` |
| `state` | Yes | string | `queued`, `running`, `succeeded`, `failed`, `cancelled` or `expired` (JOB-2.1) |
| `created_at` | Yes | string | RFC 3339, UTC |
| `started_at`, `finished_at` | No | string | RFC 3339, UTC |
| `queue_position` | No | integer | Approximate; only while `queued` |
| `progress` | No | object | `elapsed_ms`, `rows`, and `fraction` marked as approximate (EXD-7.1) |
| `result_expires_at` | No | string | Only when `succeeded` (JOB-3.4) |
| `error` | No | object | An `accipiter.error` document; only when `failed` |

Warming produces no job a user can read (JOB-8.3).
