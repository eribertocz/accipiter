# A publication written by the `mergus` program

One small project with invented data, published by the `mergus` program itself (TST-3.5a). It is
the proof that Accipiter reads what Mergus writes, and not only what this repository believes about
it. **No file under `gold/` is edited by hand.** The tests copy `gold/` and replace the folder it was
published in, `/srv/shop`, by the folder of the copy, in the JSON documents and in the `data_path`
of the DuckLake metadata, and nothing else.

## Versions

| Program | Version | Commit |
|---|---|---|
| Mergus | 0.9.1 | `18500eee8b6f0ca7aefe2bed6f863f5e76606696` (TST-3.5) |
| Menura, the command Mergus calls | 1.3.0, the version Mergus 0.9.1 pins | `4efcaea7966262396a52c71baddc8628832f43f0` |
| DuckDB and its `ducklake` and `sqlite_scanner` extensions | 2.0.1 | the official signed files |

Both programs were built with `cargo build --release --locked` on Linux x86-64. CI builds neither.
Mergus fetched `ducklake` itself; `sqlite_scanner` is the file that `just ducklake` fetches and
checks, copied to the extension folder of Mergus, `~/.cache/mergus/duckdb/extensions/v2.0.1/linux_amd64/`.

## Commands

The project, without `gold/` and without `data/orders/2026-11.csv`, was copied to `/srv/shop`, with
`mergus` and `menura` on the `PATH`. Then, in that folder:

```sh
mergus migrate --project --dry-run   # no deprecated form: nothing to change
mergus run                           # the first publication
cp <this folder>/data/orders/2026-11.csv data/orders/
mergus run                           # the second: the new rows reach `orders` and `customers`
mergus backfill orders --from 2026-10-20 --to 2026-11-05   # the third
```

The raw and ops zones, which only Mergus reads, are not kept here.

## What it holds

- `gold.sales.products` and `gold.sales.stores`: two plain tables, written by the first
  publication. The column `visits` of `stores` is a sum of integers, which Mergus writes as
  `DECIMAL(38,0)`: one value does not fit in 64 bits and the other not in a double.
- `gold.sales.orders`: partitioned by day, written by the three publications.
- `gold.sales.customers`: its column `email` is personal. Written by the first and the second.
- `ossie/shop.yaml`: the model over them.

## What changed from Mergus 0.8.0

- Each table of the manifest has a `fingerprint` (contract 1.5.0), and `data_as_of` in its
  `freshness` when it reads a source.
- The manifest names a catalog schema and a catalog state of different snapshots: a schema that
  did not change is not written again.
- The relations of the catalog documents are in the order of their names.
- `checks` of the catalog state holds the results of the integrity checks of the relationships.
- The catalog has a file more, `state_version`, which only Mergus reads.
- The pointer and the tables of the DuckLake metadata have the same form.

## What Mergus 0.9.1 cannot write

- **A summary.** A publication of a model that declares one is refused, because Menura is given a
  catalog schema without the relation of the summary: `MG-0209` in the first publication or when
  its schema changes, and `MG-0207` in a later one.
- **Periods with different versions.** Every period of a table that a publication writes takes the
  version of that publication, those that the backfill did not name included.

Both cases are tested with data built by the tests until the pin of TST-3.5 moves to a version of
Mergus that writes them; the project is then published again with both.
