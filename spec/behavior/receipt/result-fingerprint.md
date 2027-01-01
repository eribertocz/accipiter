# Receipt: result fingerprint

## Purpose

How the fingerprint of a result is computed, so that two results with the same content have the
same fingerprint whatever their row order, their batches, their format or their origin.

## Depends on

[`user-receipt.md`](user-receipt.md), [`../../executors/clickhouse.md`](../../executors/clickhouse.md), [`../../engineering/technology.md`](../../engineering/technology.md) (TEC-4).

## RCP-3 Result fingerprint

- **RCP-3.1.** The fingerprint identifies the exact content of the result: the columns, with their name and type, and the multiset of rows. It MUST NOT depend on the order of the rows or on how they were split into batches.
- **RCP-3.2.** It is computed while the data passes, in constant memory. Accipiter MUST NOT accumulate the result or per-row hashes to compute it.
- **RCP-3.3.** Each row is encoded canonically (table below) and added, as one element, to an LtHash32 sum, whose result does not depend on the order of the elements. The final fingerprint is the SHA-256 of: the schema hash, the number of rows and the LtHash32 sum. The collision security of the whole is that of its weakest step, the final SHA-256: 128 bits. **[Verified: Lewi et al. 2019, LtHash adds element hashes and its sum gives at least 200 bits, 2026-11-28]**
- **RCP-3.3a.** **Repeated rows.** LtHash has a known weakness with repeated elements: adding the same element 2^32 times in LtHash32 equals not adding it. The maximum of rows of any result, in any lane, MUST therefore be lower than 2^32; a configuration that exceeds it is invalid, reported by `accipiter check` on the key of that maximum with the message `row maximum not below 2^32` (ADM-2.11). In addition, the number of rows enters the final fingerprint.
- **RCP-3.3b.** There is no official Rust library of LtHash: the sum is implemented inside Accipiter, and the hash of each element comes from `aws-lc-rs` (TEC-2.2, TEC-4.2). The construction is `acc-fp2` (from 0.11.0, decision 0140), byte for byte:
  1. **Element hash.** The seed is the SHA-384 of the 7 ASCII bytes `acc-fp2` followed by the encoded row: 48 bytes. The element hash is the 4096 bytes of the key stream of AES-256 in counter mode (NIST SP 800-38A), with the first 32 bytes of the seed as the key and the last 16 as the first counter block, which increases by one, big-endian, modulo 2^128: that is, 4096 zero bytes encrypted. They are read as 1024 unsigned 32-bit integers in little-endian order.
  2. **Sum.** The LtHash32 sum is the lane-wise sum modulo 2^32 of the element hashes of every row, starting from 1024 zeros. Its bytes are the 1024 lanes, each in little-endian order (4096 bytes).
  3. **Schema hash.** The SHA-256 of: the number of columns (4 bytes, unsigned, network order), then for each column in order its name (4-byte length + UTF-8), its type (4-byte length + UTF-8): the RFC 8785 canonical JSON of the column object of `accipiter.result` without `name` and `nullable`, for example `{"bits":64,"signed":true,"type":"integer"}` and its nullability (1 byte: `0x01` nullable, `0x00` not).
  4. **Fingerprint.** `acc-fp2:` followed by the lower-case hexadecimal of the SHA-256 of: the schema hash (32 bytes), the number of rows (8 bytes, unsigned, network order) and the sum (4096 bytes).

  Fixed vectors of `acc-fp2` (an empty result, one row, the same rows in another order, a repeated row, one value of each type) are conformance cases. They are computed by a second, independent implementation of this construction, kept in `scripts/` and run in CI, and the Rust implementation MUST reproduce them.
- **RCP-3.4.** Combining by exclusive-or and plain addition of 256-bit hashes MUST NOT be used: the first cancels repeated rows and the second is weak against deliberate collisions.
- **RCP-3.4a.** **A fingerprint of another algorithm.** From 0.11.0 Accipiter computes only `acc-fp2`. The receipts kept by earlier versions carry a fingerprint `acc-fp1:`; they are not changed, are delivered as they are, and their signature is verified as always. Two fingerprints with different prefixes are neither equal nor different: Compare answers `same_result` `null` (RCP-6.7a), and `accipiter receipt verify --result` prints `fingerprint: another algorithm` and exits with status 1 (RCP-6.3a). Whoever wants to check an `acc-fp1` against a saved result uses that command of 0.10.0, which works without a server.
- **RCP-3.5.** The fingerprint is the same for a result delivered in `arrow` or in `json`, immediate or streamed, computed or taken from the cache.
- **RCP-3.6.** The fingerprint is guaranteed equal **within the same engine and version**. The receipt states the engine and its version. Equality between DuckDB and ClickHouse is not guaranteed.
- **RCP-3.7.** A page carries two fingerprints: its own and that of the complete result it belongs to. In its receipt, `result.rows` and `result.fingerprint` are those of the complete result, and `result.page_fingerprint` is that of the rows of the page, computed as RCP-3.3 over them. In any other receipt `page_fingerprint` is `null`.

## Fields, configuration and codes

Canonical encoding of a row (RCP-3.3):

| Logical type (Menura table EXE-3) | Bytes |
|---|---|
| Null | Tag `0x00` |
| `boolean` | Tag `0x01` + one byte: `0x01` true, `0x00` false |
| `integer` of 8 to 64 bits, signed or unsigned | Tag `0x02` + 16 signed bytes, network order |
| `integer` of 128 bits | Tag `0x02` + 32 signed bytes, network order |
| `decimal(p,s)` | Tag `0x03` + scale (1 unsigned byte) + unscaled value (16 signed bytes) |
| `float` of 32 and 64 bits | Tag `0x04` + 8 bytes IEEE 754 double precision, network order; a 32-bit value is widened exactly; every NaN as `0x7FF8000000000000`; `-0.0` as `+0.0` |
| `text` | Tag `0x05` + length (4 bytes) + UTF-8 |
| `date` | Tag `0x06` + days since 1970-01-01 (4 signed bytes) |
| `timestamp(p)` with time zone | Tag `0x07` + value in the unit `p` since 1970-01-01 UTC (8 signed bytes) |
| `timestamp(p)` without time zone | Tag `0x08` + value in the unit `p` (8 signed bytes) |
| `time` | Tag `0x09` + microseconds since midnight (8 signed bytes) |
| `binary` | Tag `0x0A` + length (4 bytes) + bytes |
| `uuid` | Tag `0x0B` + 16 bytes |
| `interval` | Tag `0x0C` + months (4 signed bytes) + days (4 signed bytes) + nanoseconds (8 signed bytes) |
| `list<T>` | Tag `0x0D` + number of elements (4 bytes) + each element with its own encoding; a null element is tag `0x00` |

Every multi-byte field of the construction is in network order (big-endian), except the lanes of the LtHash32 sum, which are little-endian (RCP-3.3b). Signed values are two's complement; counts and lengths are unsigned, and a length counts bytes (for `text`, the bytes of its UTF-8). The row is the concatenation of its values in column order. The schema hash is the SHA-256 of
the list of (name, logical type, nullable) in that order. The prefix `acc-fp2:` identifies the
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
| 9 | A receipt kept by 0.10.0, read, verified online and compared with one of 0.11.0 of the same query | The same bytes; signature valid; `same_result` `null` | RCP-3.4a |
| 10 | One million rows of 10 columns, on one core of the machine of the benchmark | At most 10 microseconds for each row, its encoding included | RCP-3.3b |

## Open verification

