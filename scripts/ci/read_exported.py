"""Write what pyarrow reads in exported files, as one JSON array with one object per file.

`external_reader.py` runs it in the environment that has pyarrow. Of each file it writes the value
of the metadata key `accipiter.receipt` and, for each column, its name, its type, whether it admits
nulls, and its values: a boolean, an integer, a float or a text as JSON has it; a decimal and a date
as their text; a binary in hexadecimal; a time and a timestamp as their count of units; an interval
as its months, days and nanoseconds; a list as an array; and a null as `null`.

Usage: read_exported.py <file> [<file> ...]
"""
import json
import pathlib
import sys

import pyarrow
import pyarrow.ipc
import pyarrow.parquet

RECEIPT = b"accipiter.receipt"


def value(scalar):
    """Return the JSON form of one value."""
    kind = scalar.type
    if not scalar.is_valid:
        return None
    if pyarrow.types.is_list(kind):
        return [value(element) for element in scalar.values]
    if pyarrow.types.is_timestamp(kind) or pyarrow.types.is_time(kind):
        return scalar.value
    if pyarrow.types.is_binary(kind) or pyarrow.types.is_fixed_size_binary(kind):
        return scalar.as_py().hex()
    if pyarrow.types.is_decimal(kind) or pyarrow.types.is_date(kind):
        return str(scalar.as_py())
    if pyarrow.types.is_interval(kind):
        return list(scalar.as_py())
    return scalar.as_py()


def read(path):
    """Return the metadata of a file, by its first bytes Parquet or Arrow, and its table."""
    if path.read_bytes()[:4] == b"PAR1":
        file = pyarrow.parquet.ParquetFile(path)
        return file.metadata.metadata, file.read()
    with pyarrow.ipc.open_file(path) as file:
        return file.metadata, file.read_all()


def description(path):
    """Return what is read in the file `path`."""
    metadata, table = read(path)
    table.validate(full=True)
    columns = [
        {
            "name": field.name,
            "type": str(field.type),
            "nullable": field.nullable,
            "values": [value(scalar) for scalar in column],
        }
        for field, column in zip(table.schema, table.columns)
    ]
    receipt = (metadata or {}).get(RECEIPT)
    return {"receipt": receipt and receipt.decode("ascii"), "columns": columns}


if __name__ == "__main__":
    print(json.dumps([description(pathlib.Path(name)) for name in sys.argv[1:]]))
