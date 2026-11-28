#!/usr/bin/env python3
"""Check the contract schemas and their examples (CON-1.1, TST-2.2).

Every schema must be a valid JSON Schema; every example must validate against its schema; and
removing any required field from an example must make it invalid. Exits 1 on the first group of
failures. Requires the `jsonschema` package at the version pinned in CI.
"""
import copy
import json
import pathlib
import sys

from jsonschema import Draft202012Validator, FormatChecker

CONTRACTS = pathlib.Path(__file__).resolve().parent.parent / "spec" / "contracts"


def main():
    failures = []
    schemas = sorted((CONTRACTS / "schemas").glob("*.schema.json"))
    for schema_path in schemas:
        name = schema_path.name.removesuffix(".schema.json")
        schema = json.loads(schema_path.read_text(encoding="utf-8"))
        Draft202012Validator.check_schema(schema)
        validator = Draft202012Validator(schema, format_checker=FormatChecker())
        example_path = CONTRACTS / "examples" / f"{name}.json"
        if not example_path.exists():
            failures.append(f"{name}: no example")
            continue
        example = json.loads(example_path.read_text(encoding="utf-8"))
        failures += [f"{name}: {error.message}" for error in validator.iter_errors(example)]
        for field in schema["required"]:
            broken = copy.deepcopy(example)
            broken.pop(field, None)
            if validator.is_valid(broken):
                failures.append(f"{name}: still valid without required field '{field}'")
    examples = {p.stem for p in (CONTRACTS / "examples").glob("*.json")}
    orphans = examples - {p.name.removesuffix(".schema.json") for p in schemas}
    failures += [f"{name}: example without a schema" for name in sorted(orphans)]
    for failure in failures:
        print(failure)
    print(f"{len(schemas)} schemas, {len(failures)} failures")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
