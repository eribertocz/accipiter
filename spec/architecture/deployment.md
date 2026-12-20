# Deployment

## Purpose

How Accipiter is shipped and run, and what a deployment depends on.

## Depends on

[`storage.md`](storage.md), [`../behavior/identity/token-validation.md`](../behavior/identity/token-validation.md) (IDN-3.8).

## OPS-1 Deployment

- **OPS-1.1.** Accipiter ships as one release archive per platform with two binaries: `accipiter`, the main process and the command line, and `accipiter-worker`, one worker process. The main process starts each worker from the `accipiter-worker` binary in its own directory, and refuses to start if it is missing.
- **OPS-1.2.** A replica of Accipiter keeps nothing irreplaceable on its disk or in its memory. After a replica is killed without warning and its local temporary disk is emptied, another replica answers the status of every request the killed one had recorded (API-6.1), delivers every receipt it had kept (API-4.2) and accepts every session ticket it had signed; only the requests in flight on it are lost, and they end without a receipt.
- **OPS-1.3.** Several replicas MAY serve at once behind a load balancer without affinity: any replica serves any request.
- **OPS-1.4.** The clock of every machine MUST be synchronized. At start-up, Accipiter compares its clock with the time in the responses of the issuers: the HTTP `Date` header of each issuer's discovery response at start-up. With a difference above that issuer's clock tolerance (IDN-3.8) it raises the alarm `clock_skew`; a response without a valid `Date` header is not compared and raises nothing.
- **OPS-1.5.** Accipiter runs as an unprivileged system user and needs no privilege.
- **OPS-1.6.** The external dependencies of a deployment are a closed list: one or more identity issuers; the data stores; an object store; a secret store; and, optionally, an OpenTelemetry collector that receives OTLP (OPS-5.1). No other server.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | One of two replicas is killed under load | Only its in-flight requests fail; nothing is lost | OPS-1.2 |
| 2 | Requests alternated between two replicas, with a session | Same figures | OPS-1.3 |
