"""Second, independent implementation of the result fingerprint `acc-fp1` (RCP-3.3b).

It computes the fixed vectors of `conformance/golden/fingerprint/`, which the Rust implementation
of `accipiter-receipt` MUST reproduce. It uses only the standard library (`hashlib`, `hmac`) and
shares no code with the Rust implementation.

A vector is a JSON file with `columns`, `rows` and `fingerprint`:

- a column is `{"name": …, "type": {…}, "nullable": …}`, where `type` is the column object of
  `accipiter.result` without `name` and `nullable`, for example
  `{"type": "integer", "bits": 64, "signed": true}`;
- a value is `null` or an object with one member that names its encoding: `boolean`, `integer`
  (a column of 8 to 64 bits, decimal text), `integer128` (decimal text), `decimal`
  (`{"scale": s, "unscaled": "…"}`), `float64` (the 16 hexadecimal digits of the bits), `float32`
  (the 8 hexadecimal digits of the bits), `text`, `date` (days), `timestamp_with_time_zone`,
  `timestamp_without_time_zone`, `time` (decimal text), `binary` and `uuid` (hexadecimal),
  `interval` (`{"months": m, "days": d, "nanoseconds": "n"}`) and `list` (an array of values).

Usage: fingerprint_reference.py [--write] [<directory>]. Without `--write` it checks that every
vector's `fingerprint` is the one computed here, prints `ok fingerprint-reference` or one `FAIL`
line per vector, and exits with 1 on a failure. With `--write` it stores the computed fingerprints.
"""
import hashlib
import hmac
import json
import math
import pathlib
import struct
import sys

SALT = b"acc-fp1"
INFO = b"acc-fp1 lthash32"
LANES = 1024
LANE_BYTES = 4
PREFIX = "acc-fp1:"
VECTORS = pathlib.Path(__file__).resolve().parent.parent / "conformance" / "golden" / "fingerprint"
CANONICAL_NAN = 0x7FF8000000000000


class EncodingError(ValueError):
    """A value or a column that the construction cannot encode."""


def hkdf_sha512(key_material, length):
    """Return `length` bytes of HKDF-SHA-512 (RFC 5869) with the salt and info of `acc-fp1`."""
    pseudorandom_key = hmac.new(SALT, key_material, hashlib.sha512).digest()
    output, block, counter = b"", b"", 1
    while len(output) < length:
        block = hmac.new(pseudorandom_key, block + INFO + bytes([counter]), hashlib.sha512).digest()
        output += block
        counter += 1
    return output[:length]


def element_hash(encoded_row):
    """Return the 1024 little-endian 32-bit lanes of the element hash of one encoded row."""
    expanded = hkdf_sha512(encoded_row, LANES * LANE_BYTES)
    return list(struct.unpack(f"<{LANES}I", expanded))


def signed(number, width, low, high):
    """Return `number` as `width` signed big-endian bytes, if it lies in [low, high]."""
    if not low <= number <= high:
        raise EncodingError(f"{number} is outside [{low}, {high}]")
    return number.to_bytes(width, "big", signed=True)


def length_prefixed(data):
    """Return a 4-byte unsigned big-endian length followed by `data`."""
    if len(data) >= 2**32:
        raise EncodingError("a length does not fit in 4 bytes")
    return struct.pack(">I", len(data)) + data


def float_bytes(number):
    """Return the 8 bytes of a double, with every NaN canonical and -0.0 as +0.0."""
    if math.isnan(number):
        return CANONICAL_NAN.to_bytes(8, "big")
    if number == 0.0:
        number = 0.0
    return struct.pack(">d", number)


def encode_scalar(kind, content):
    """Return the tag and bytes of a value that is not a list."""
    encoders = {
        "boolean": lambda: b"\x01" + (b"\x01" if content else b"\x00"),
        "integer": lambda: b"\x02" + signed(int(content), 16, -(2**63), 2**64 - 1),
        "integer128": lambda: b"\x02" + signed(int(content), 32, -(2**127), 2**128 - 1),
        "decimal": lambda: b"\x03" + bytes([content["scale"]])
        + signed(int(content["unscaled"]), 16, -(2**127), 2**127 - 1),
        "float64": lambda: b"\x04" + float_bytes(struct.unpack(">d", bytes.fromhex(content))[0]),
        "float32": lambda: b"\x04" + float_bytes(struct.unpack(">f", bytes.fromhex(content))[0]),
        "text": lambda: b"\x05" + length_prefixed(content.encode("utf-8")),
        "date": lambda: b"\x06" + signed(content, 4, -(2**31), 2**31 - 1),
        "timestamp_with_time_zone": lambda: b"\x07" + signed(int(content), 8, -(2**63), 2**63 - 1),
        "timestamp_without_time_zone": lambda: b"\x08"
        + signed(int(content), 8, -(2**63), 2**63 - 1),
        "time": lambda: b"\x09" + signed(int(content), 8, -(2**63), 2**63 - 1),
        "binary": lambda: b"\x0a" + length_prefixed(bytes.fromhex(content)),
        "uuid": lambda: b"\x0b" + uuid_bytes(content),
        "interval": lambda: b"\x0c" + signed(content["months"], 4, -(2**31), 2**31 - 1)
        + signed(content["days"], 4, -(2**31), 2**31 - 1)
        + signed(int(content["nanoseconds"]), 8, -(2**63), 2**63 - 1),
    }
    if kind not in encoders:
        raise EncodingError(f"unknown value kind {kind!r}")
    return encoders[kind]()


def uuid_bytes(content):
    """Return the 16 bytes of a UUID written as 32 hexadecimal digits."""
    data = bytes.fromhex(content)
    if len(data) != 16:
        raise EncodingError("a uuid has 16 bytes")
    return data


def encode_value(value):
    """Return the canonical encoding of one value (the table of RCP-3.3)."""
    if value is None:
        return b"\x00"
    if not isinstance(value, dict) or len(value) != 1:
        raise EncodingError("a value is null or an object with one member")
    (kind, content), = value.items()
    if kind == "list":
        if len(content) >= 2**32:
            raise EncodingError("a list length does not fit in 4 bytes")
        return b"\x0d" + struct.pack(">I", len(content)) + b"".join(map(encode_value, content))
    return encode_scalar(kind, content)


def encode_row(row):
    """Return the concatenation of the encodings of the values of one row, in column order."""
    return b"".join(encode_value(value) for value in row)


def type_text(logical_type):
    """Return the RFC 8785 canonical JSON of a column type (integers, strings, booleans only)."""
    return json.dumps(logical_type, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def schema_hash(columns):
    """Return the SHA-256 of the column count and each column's name, type and nullability."""
    digest = hashlib.sha256(struct.pack(">I", len(columns)))
    for column in columns:
        digest.update(length_prefixed(column["name"].encode("utf-8")))
        digest.update(length_prefixed(type_text(column["type"]).encode("utf-8")))
        digest.update(b"\x01" if column["nullable"] else b"\x00")
    return digest.digest()


def fingerprint(columns, rows):
    """Return the `acc-fp1:` fingerprint of a result."""
    lanes = [0] * LANES
    for row in rows:
        if len(row) != len(columns):
            raise EncodingError("a row has as many values as there are columns")
        lanes = [(total + part) % 2**32 for total, part in zip(lanes, element_hash(encode_row(row)))]
    digest = hashlib.sha256(schema_hash(columns))
    digest.update(struct.pack(">Q", len(rows)))
    digest.update(struct.pack(f"<{LANES}I", *lanes))
    return PREFIX + digest.hexdigest()


def vector_files(directory):
    """Return the vector files of a directory, sorted by name."""
    return sorted(pathlib.Path(directory).glob("*.json"))


def failures(directory):
    """Return one message per vector whose stored fingerprint differs from the computed one."""
    messages = []
    files = vector_files(directory)
    if not files:
        messages.append(f"RCP-3.3b: no vector in {directory}")
    for path in files:
        vector = json.loads(path.read_text(encoding="utf-8"))
        try:
            computed = fingerprint(vector["columns"], vector["rows"])
        except (EncodingError, KeyError, TypeError, ValueError) as error:
            messages.append(f"RCP-3.3b: {path.name} cannot be computed: {error}")
            continue
        if vector.get("fingerprint") != computed:
            messages.append(f"RCP-3.3b: {path.name} stores {vector.get('fingerprint')}, computed {computed}")
    return messages


def write(directory):
    """Store the computed fingerprint in every vector of a directory."""
    for path in vector_files(directory):
        vector = json.loads(path.read_text(encoding="utf-8"))
        vector["fingerprint"] = fingerprint(vector["columns"], vector["rows"])
        path.write_text(json.dumps(vector, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main(arguments):
    """Entry point: check the vectors, or store them with `--write`."""
    should_write = "--write" in arguments
    rest = [argument for argument in arguments if argument != "--write"]
    directory = pathlib.Path(rest[0]) if rest else VECTORS
    if should_write:
        write(directory)
        return 0
    messages = failures(directory)
    if messages:
        print("FAIL fingerprint-reference")
        for message in messages:
            print(message)
        return 1
    print("ok fingerprint-reference")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
