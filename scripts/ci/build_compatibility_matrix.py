"""Build the compatibility matrix of a release from the CI results of its commit (CIN-5).

Usage:
    build_compatibility_matrix.py --results <results.json> --output <directory>
    build_compatibility_matrix.py --required <version>

The first form writes `compatibility-matrix.json` and `compatibility-matrix.md` into the output
directory. The matrix is never written by hand (CIN-5.1): CI writes the results file, which holds

    {
      "accipiter_version": "0.3.0",
      "commit": "<sha>",
      "checks": {"<check name>": "<conclusion>", ...},
      "rows": [{"platform": ..., "checks": ["<check name>", ...], <fields of CIN-5.2>}, ...]
    }

Each row of the matrix carries the fields of CIN-5.2; a field with no value in the version is
written `n/a`. If a check that a row depends on did not run or did not pass, or a row depends on
no check, the builder fails and writes nothing (CIN-5.4).

The second form prints `true` when the version must publish a matrix (from 0.3.0, CIN-5.1) and
`false` otherwise.
"""
import json
import pathlib
import sys

FIRST_VERSION = (0, 3, 0)
NOT_APPLICABLE = "n/a"
JSON_NAME = "compatibility-matrix.json"
MARKDOWN_NAME = "compatibility-matrix.md"
# The fields of CIN-5.2, in order, with their column titles. The first two come from the release.
FIELDS = (
    ("accipiter_version", "Accipiter"),
    ("commit", "Commit"),
    ("platform", "Platform"),
    ("menura_version", "Menura"),
    ("engine", "Engine"),
    ("engine_version", "Engine version"),
    ("time_zone_data_version", "Time-zone data"),
    ("manifest_contract_version", "Mergus manifest contract"),
    ("identity_providers", "Identity providers"),
    ("mcp_protocol_version", "MCP protocol"),
    ("adbc_driver_version", "ADBC driver"),
    ("tests_passed", "Tests passed"),
    ("tests_total", "Tests total"),
)
RELEASE_FIELDS = ("accipiter_version", "commit")
USAGE = (
    "usage: build_compatibility_matrix.py --results <results.json> --output <directory>\n"
    "       build_compatibility_matrix.py --required <version>"
)


def matrix_required(version):
    """Return whether a release of `version` (`x.y.z`) publishes a matrix (CIN-5.1)."""
    return tuple(int(number) for number in version.split(".")) >= FIRST_VERSION


def written(value):
    """Return a field value as the matrix writes it: `n/a` when the version has none."""
    if value is None or value == "" or value == []:
        return NOT_APPLICABLE
    return value


def providers(value):
    """Return the identity providers of a row as `name version` texts."""
    if not value:
        return None
    return [f"{provider['name']} {provider['version']}" for provider in value]


def matrix_row(results, row):
    """Return one row of the matrix, with every field of CIN-5.2."""
    source = {**row, **{field: results.get(field) for field in RELEASE_FIELDS}}
    source["identity_providers"] = providers(row.get("identity_providers"))
    return {field: written(source.get(field)) for field, _ in FIELDS}


def row_label(row):
    """Name a row in a message by its platform and its engine."""
    return f"{row.get('platform', NOT_APPLICABLE)}/{row.get('engine') or NOT_APPLICABLE}"


def row_problems(checks, row):
    """Return one problem per check of the row that did not run or did not pass (CIN-5.4)."""
    depends_on = row.get("checks", [])
    if not depends_on:
        return [f"CIN-5.4: row {row_label(row)} depends on no check"]
    problems = []
    for check in sorted(depends_on):
        if check not in checks:
            problems.append(f"CIN-5.4: check '{check}' of row {row_label(row)} did not run")
        elif checks[check] != "success":
            problems.append(
                f"CIN-5.4: check '{check}' of row {row_label(row)} did not pass ({checks[check]})"
            )
    return problems


def build(results):
    """Return the rows of the matrix and the problems that forbid publishing it."""
    rows = results.get("rows", [])
    problems = [problem for row in rows for problem in row_problems(results.get("checks", {}), row)]
    if not rows:
        problems.append("CIN-5.4: the results hold no row")
    matrix = sorted(
        (matrix_row(results, row) for row in rows),
        key=lambda row: (row["platform"], row["engine"], row["engine_version"]),
    )
    return matrix, problems


def cell(value):
    """Write one value as a Markdown table cell."""
    text = ", ".join(value) if isinstance(value, list) else str(value)
    return text.replace("|", "\\|")


def markdown(rows):
    """Return the Markdown table of the matrix."""
    lines = [
        "# Compatibility matrix",
        "",
        "| " + " | ".join(title for _, title in FIELDS) + " |",
        "|" + "---|" * len(FIELDS),
    ]
    lines.extend("| " + " | ".join(cell(row[field]) for field, _ in FIELDS) + " |" for row in rows)
    return "\n".join(lines) + "\n"


def write(rows, directory):
    """Write the JSON document and the Markdown table of the matrix into `directory`."""
    directory.mkdir(parents=True, exist_ok=True)
    document = json.dumps({"rows": rows}, indent=2, ensure_ascii=False) + "\n"
    (directory / JSON_NAME).write_text(document, encoding="utf-8")
    (directory / MARKDOWN_NAME).write_text(markdown(rows), encoding="utf-8")


def main(arguments):
    """Entry point: print one line and the problems; return 1 if no matrix may be published."""
    if len(arguments) == 2 and arguments[0] == "--required":
        print("true" if matrix_required(arguments[1]) else "false")
        return 0
    if len(arguments) != 4 or arguments[0::2] != ["--results", "--output"]:
        print(USAGE, file=sys.stderr)
        return 2
    try:
        results = json.loads(pathlib.Path(arguments[1]).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(f"FAIL compatibility-matrix\nCIN-5.4: no results file: {type(error).__name__}")
        return 1
    rows, problems = build(results)
    if problems:
        print("\n".join(["FAIL compatibility-matrix", *problems]))
        return 1
    write(rows, pathlib.Path(arguments[3]))
    print("ok compatibility-matrix")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
