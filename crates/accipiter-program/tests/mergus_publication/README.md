# A publication written by the `mergus` program

One small project with invented data, published by the `mergus` program itself (TST-3.5a). It is
the proof that Accipiter reads what Mergus writes, and not only what this repository believes about
it. **No file under `gold/` is edited by hand.** The tests copy `gold/` and replace the folder it was
published in, `/srv/shop`, by the folder of the copy, in the JSON documents and in the `data_path`
of the DuckLake metadata, and nothing else.

## Versions

| Program | Version | Commit |
|---|---|---|
| Mergus | 0.8.0 | `9989f3944adb52786f3e6400269cd0a18324c770` (TST-3.5) |
| Menura, the command Mergus calls | 1.3.0, the version Mergus 0.8.0 pins | `4efcaea7966262396a52c71baddc8628832f43f0` |
| DuckDB and its `ducklake` and `sqlite_scanner` extensions | 2.0.1 | the official signed files |

Both programs were built with `cargo build --release --locked` on Linux x86-64. CI builds neither.

## Commands

The project, without `gold/` and without `data/orders/2026-11.csv`, was copied to `/srv/shop`, with
`mergus` and `menura` on the `PATH`. Then, in that folder:

```sh
mergus run                       # the first publication
cp <this folder>/data/orders/2026-11.csv data/orders/
mergus run                       # loads the new file; no table is computed again
rm -r .mergus                    # the cached results, which Mergus 0.8.0 would use again
mergus backfill orders --from 2026-10-20 --to 2026-11-05
```

The raw and ops zones, which only Mergus reads, are not kept here.

## What it holds

- `gold.sales.products` and `gold.sales.stores`: two plain tables.
- `gold.sales.orders`: partitioned by day, written by the first and the last publication.
- `gold.sales.customers`: its column `email` is personal.
- `ossie/shop.yaml`: the model over them.

## What Mergus 0.8.0 cannot write

- **A summary.** The first publication of a model that declares one is refused (`MG-0209`, then
  `MG-0207`), because Menura is given a catalog schema without the relation of the summary. When a
  table of that name exists already, its build fails (`MG-0210`): the query of Menura reads
  `"gold"."sales"."orders"`, and Mergus names its view `"gold.sales.orders"`. The integrity checks
  of the relationships fail the same way, so `checks` is empty in the catalog state.
- **Periods with different versions.** Every period of a table that a publication writes takes the
  version of that publication.

Both cases are tested with data built by the tests until the pin of TST-3.5 moves to a version of
Mergus that writes them; the project is then published again with both.
