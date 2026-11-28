# Receipt: result fingerprint

## Purpose

How the fingerprint of a result is computed, so that two results with the same content have the
same fingerprint whatever their row order, their batches, their format or their origin.

## Depends on

[`user-receipt.md`](user-receipt.md), [`../../executors/clickhouse.md`](../../executors/clickhouse.md), [`../../engineering/technology.md`](../../engineering/technology.md) (TEC-4).

## RCP-3 Result fingerprint

- **RCP-3.1.** The fingerprint identifies the exact content of the result: the columns, with their name and type, and the multiset of rows. It MUST NOT depend on the order of the rows or on how they were split into batches.
- **RCP-3.2.** It is computed while the data passes, in constant memory. Accipiter MUST NOT accumulate the result or per-row hashes to compute it.
- **RCP-3.3.** Each row is encoded canonically (table below) and added, as one element, to an LtHash32 sum, whose result does not depend on the order of the elements. The final fingerprint is the SHA-256 of: the schema hash, the number of rows and the LtHash32 sum. **[Verified: Lewi et al. 2019, LtHash adds element hashes and gives at least 200 bits of collision security, 2026-11-28]**
- **RCP-3.3a.** **Repeated rows.** LtHash has a known weakness with repeated elements: adding the same element 2^32 times in LtHash32 equals not adding it. The maximum of rows of any result, in any lane, MUST therefore be lower than 2^32; a configuration that exceeds it is invalid. In addition, the number of rows enters the final fingerprint.
- **RCP-3.3b.** There is no official Rust library of LtHash: it is implemented inside Accipiter and MUST give the same results as the test vectors of the reference implementation. **[To verify]**
- **RCP-3.4.** Combining by exclusive-or and plain addition of 256-bit hashes MUST NOT be used: the first cancels repeated rows and the second is weak against deliberate collisions.
- **RCP-3.5.** The fingerprint is the same for a result delivered in `arrow` or in `json`, immediate or streamed, computed or taken from the cache.
- **RCP-3.6.** The fingerprint is guaranteed equal **within the same engine and version**. The receipt states the engine and its version. Equality between DuckDB and ClickHouse is not guaranteed.
- **RCP-3.7.** A page carries two fingerprints: its own and that of the complete result it belongs to.

## Fields, configuration and codes

Canonical encoding of a row (RCP-3.3):

| Logical type (Menura table EXE-3) | Bytes |
|---|---|
| Null | Tag `0x00` |
| `boolean` | Tag `0x01` + one byte |
| `integer` of 8 to 64 bits, signed or unsigned | Tag `0x02` + 16 signed bytes, network order |
| `integer` of 128 bits | Tag `0x02` + 32 signed bytes, network order |
| `decimal(p,s)` | Tag `0x03` + scale (1 byte) + unscaled value (16 signed bytes) |
| `float` of 32 and 64 bits | Tag `0x04` + 8 bytes IEEE 754 double precision; every NaN as one single pattern |
| `text` | Tag `0x05` + length (4 bytes) + UTF-8 |
| `date` | Tag `0x06` + days since 1970-01-01 (4 signed bytes) |
| `timestamp(p)` with time zone | Tag `0x07` + value in the unit `p` since 1970-01-01 UTC (8 signed bytes) |
| `timestamp(p)` without time zone | Tag `0x08` + value in the unit `p` (8 signed bytes) |
| `time` | Tag `0x09` + microseconds since midnight (8 bytes) |
| `binary` | Tag `0x0A` + length (4 bytes) + bytes |
| `uuid` | Tag `0x0B` + 16 bytes |
| `interval` | Tag `0x0C` + months (4 bytes) + days (4 bytes) + nanoseconds (8 bytes) |
| `list<T>` | Tag `0x0D` + number of elements (4 bytes) + each element with its own encoding |

The row is the concatenation of its values in column order. The schema hash is the SHA-256 of
the list of (name, logical type, nullable) in that order. The prefix `acc-fp1:` identifies the
version of the algorithm; a change of the algorithm changes the prefix. The unit of a
`timestamp` and the width of an integer are part of the logical type, which enters the schema
hash. **[Verified: Menura specification author, type table EXE-3, 2026-11-28]**

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The same result with the rows in another order | Same fingerprint | RCP-3.1 |
| 2 | The same result split into different batches | Same fingerprint | RCP-3.1 |
| 3 | A result with two identical rows against the same without them | Different fingerprints | RCP-3.4 |
| 4 | One value changed in one cell | Different fingerprint | RCP-3.1 |
| 5 | A column renamed | Different fingerprint | RCP-3.1 |
| 6 | `arrow` against `json` | Same fingerprint | RCP-3.5 |
| 7 | A result of one hundred million rows | Constant memory while computing the fingerprint | RCP-3.2 |
| 8 | Page 3 of a result | Fingerprint of the page and fingerprint of the total | RCP-3.7 |

## Open verification

- RCP-3.3b: the test vectors of the reference implementation (Folly) and its expansion function (TEC-4.2).
