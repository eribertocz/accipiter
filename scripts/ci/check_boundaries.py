"""Check `boundaries`: engines, protocols, the clock and randomness stay in their crates.

- ENG-1.5: only the executor of an engine, and the worker for DuckDB, names that engine.
- ENG-1.6: only the door of a protocol names its protocol libraries, and `accipiter-http` those of
  HTTP, which the API and MCP doors share; except the outbound HTTPS clients of
  `accipiter-identity`, `accipiter-program` and `accipiter-storage`.
- TEC-3.4: only `accipiter-program` names the OpenTelemetry crates.
- ENG-4.2: only the real clock reads the system time; only the real randomness generates
  randomness.

The check reads every Rust file of every crate of the workspace and every crate manifest. Rust
comments, documentation and string and character literals are not matched: only identifiers and
paths. Engines are matched case-insensitively anywhere inside an identifier; libraries are matched
as the first segment of a path, after `use` or after `extern crate`.
"""
import dataclasses
import re
import sys

import workspace

# Allowed places. Each entry is a crate name and, optionally, one file of that crate relative to
# the crate directory. Every new allowance is a change of this table, visible in review.
ALLOWED_PLACES = {
    # ENG-1.5: a contract type may name an engine when the name is a value the contract defines;
    # each such file of `accipiter-contracts` is listed one by one.
    "duckdb": (
        ("accipiter-executor-duckdb", None),
        ("accipiter-worker", None),
        ("accipiter-contracts", "src/documents/receipt.rs"),
    ),
    # No ClickHouse executor is a crate of the workspace yet (audit of 2026-12-14, F-31): the
    # version that adds `accipiter-executor-clickhouse` adds it back here.
    "clickhouse": (("accipiter-contracts", "src/documents/receipt.rs"),),
    # ENG-1.6: what the API and MCP doors do alike with HTTP is in `accipiter-http`.
    # `accipiter-functions`, which they share too, knows no HTTP and is not here.
    "http": (
        ("accipiter-door-api", None),
        ("accipiter-door-mcp", None),
        ("accipiter-http", None),
    ),
    # ENG-1.6 exception: `accipiter-identity` MAY use an outbound HTTPS client, only to read the
    # documents and keys of issuers (IDN-2.4, IDN-4) and to call introspection (IDN-9). It uses
    # exactly the libraries of `OUTBOUND_HTTPS_LIBRARIES`, and no other one of HTTP.
    # ENG-1.6 second exception: `accipiter-program` MAY use the same libraries, only for the
    # command `accipiter admin` (ADM-1.4) and for the OTLP export of telemetry (OPS-5.1).
    # ENG-1.6 third exception: `accipiter-storage` MAY use the same libraries, only for its S3
    # client (TEC-4.3, decision 0065).
    "outbound-https": (
        ("accipiter-door-api", None),
        ("accipiter-door-mcp", None),
        ("accipiter-http", None),
        ("accipiter-identity", None),
        ("accipiter-program", None),
        ("accipiter-storage", None),
    ),
    # TEC-3.4: the OpenTelemetry crates are used in one crate only, where the OTLP export lives
    # (decision 0056). Every other crate emits through the `tracing` facade.
    "opentelemetry": (("accipiter-program", None),),
    # The SQL door is not a crate of the workspace yet (audit of 2026-12-14, F-31): no crate names
    # its protocol libraries. The version that adds `accipiter-door-sql` adds it back here. The MCP
    # door has no library of its own (TEC-3.3).
    "door-sql": (),
    "system-time": (("accipiter-ports", "src/clock/system.rs"),),
    "randomness": (("accipiter-ports", "src/randomness/system.rs"),),
}

# The crates of this workspace are named after the engines they wrap. Naming such a crate is
# naming the executor, not the engine, so identifiers and dependencies with this prefix pass.
WORKSPACE_IDENTIFIER_PREFIX = "accipiter_"
WORKSPACE_DEPENDENCY_PREFIX = "accipiter-"

ENGINES = (("duckdb", "DuckDB"), ("clickhouse", "ClickHouse"))
# The HTTP libraries that the outbound HTTPS clients also use.
OUTBOUND_HTTPS_LIBRARIES = ("hyper", "hyper-util", "hyper-rustls")
PROTOCOL_LIBRARIES = {
    "axum": "http",
    **{library: "outbound-https" for library in OUTBOUND_HTTPS_LIBRARIES},
    "http": "http",
    "tower-http": "http",
    "tonic": "door-sql",
    "arrow-flight": "door-sql",
}
# Every crate whose name contains this word is an OpenTelemetry crate (TEC-3.4).
OPENTELEMETRY_WORD = "opentelemetry"
RANDOMNESS_LIBRARIES = ("rand", "getrandom", "fastrand")
# Clock reads, as sequences of path segments: the standard library, `chrono` and `time`.
CLOCK_READS = (
    ("SystemTime", "now"),
    ("Instant", "now"),
    ("UNIX_EPOCH",),
    ("Utc", "now"),
    ("Local", "now"),
    ("OffsetDateTime", "now_utc"),
    ("OffsetDateTime", "now_local"),
)

TOKEN = re.compile(
    r"(?P<space>\s+)"
    r"|(?P<line_comment>//[^\n]*)"
    r"|(?P<block_comment>/\*)"
    r"|(?P<raw_string>b?r(?P<hashes>#*)\")"
    r"|(?P<string>b?\"(?:[^\"\\]|\\.)*\")"
    r"|(?P<character>b?'(?:[^'\\\n]|\\[^\n]+?)')"
    r"|(?P<identifier>[A-Za-z_][A-Za-z0-9_]*)"
    r"|(?P<path_separator>::)"
    r"|(?P<other>.)",
    re.S,
)


@dataclasses.dataclass(frozen=True)
class Token:
    """One identifier or punctuation of Rust code, with its line."""

    text: str
    line: int
    is_identifier: bool


def skip_block_comment(text, start):
    """Return the index just after the (possibly nested) block comment opening at `start`."""
    depth, index = 0, start
    while index < len(text):
        if text.startswith("/*", index):
            depth, index = depth + 1, index + 2
        elif text.startswith("*/", index):
            depth, index = depth - 1, index + 2
            if depth == 0:
                return index
        else:
            index += 1
    return index


def tokens(text):
    """Return the identifiers and punctuation of Rust code, without comments and literals."""
    result, index = [], 0
    while index < len(text):
        match = TOKEN.match(text, index)
        kind = match.lastgroup
        end = match.end()
        if kind == "block_comment":
            end = skip_block_comment(text, index)
        elif kind == "raw_string":
            closing = text.find('"' + match.group("hashes"), end)
            end = len(text) if closing < 0 else closing + 1 + len(match.group("hashes"))
        elif kind in ("identifier", "path_separator", "other"):
            line = text.count("\n", 0, index) + 1
            result.append(Token(match.group(), line, kind == "identifier"))
        index = end
    return result


def is_path_root(sequence, index):
    """Tell whether the identifier at `index` starts a path, a `use` or an `extern crate`."""
    previous = sequence[index - 1].text if index > 0 else ""
    if previous in ("use", "crate"):
        return True
    following = sequence[index + 1].text if index + 1 < len(sequence) else ""
    if following != "::":
        return False
    if previous != "::":
        return previous != "."
    before = sequence[index - 2] if index > 1 else None
    return before is None or not (before.is_identifier or before.text == ">")


def follows(sequence, index, segments):
    """Tell whether the path segments `segments` start at `index`."""
    for offset, segment in enumerate(segments):
        position = index + 2 * offset
        if position >= len(sequence) or sequence[position].text != segment:
            return False
        if offset and sequence[position - 1].text != "::":
            return False
    return True


def findings(sequence):
    """Yield (subject, line, message) for every boundary-relevant name in a token sequence."""
    for index, token in enumerate(sequence):
        if not token.is_identifier:
            continue
        lowered = token.text.lower()
        if not lowered.startswith(WORKSPACE_IDENTIFIER_PREFIX):
            for engine, label in ENGINES:
                if engine in lowered:
                    yield engine, token.line, "ENG-1.5", f"names {label} ({token.text})"
        root = is_path_root(sequence, index)
        library = token.text.replace("_", "-")
        if root and library in PROTOCOL_LIBRARIES:
            yield PROTOCOL_LIBRARIES[library], token.line, "ENG-1.6", f"names the protocol library {token.text}"
        if root and OPENTELEMETRY_WORD in lowered:
            yield "opentelemetry", token.line, "TEC-3.4", f"names OpenTelemetry ({token.text})"
        if root and token.text in RANDOMNESS_LIBRARIES:
            yield "randomness", token.line, "ENG-4.2", f"generates randomness ({token.text})"
        if root and follows(sequence, index, ("aws_lc_rs", "rand")):
            yield "randomness", token.line, "ENG-4.2", "generates randomness (aws_lc_rs::rand)"
        for segments in CLOCK_READS:
            if follows(sequence, index, segments):
                yield "system-time", token.line, "ENG-4.2", f"reads the system time ({'::'.join(segments)})"


def dependency_findings(name):
    """Yield (subject, rule, message) for one direct dependency of a crate."""
    lowered = name.lower()
    if not lowered.startswith(WORKSPACE_DEPENDENCY_PREFIX):
        for engine, label in ENGINES:
            if engine in lowered:
                yield engine, "ENG-1.5", f"depends on {label} ({name})"
    if lowered in PROTOCOL_LIBRARIES:
        yield PROTOCOL_LIBRARIES[lowered], "ENG-1.6", f"depends on the protocol library {name}"
    if OPENTELEMETRY_WORD in lowered:
        yield "opentelemetry", "TEC-3.4", f"depends on OpenTelemetry ({name})"
    if lowered in RANDOMNESS_LIBRARIES:
        yield "randomness", "ENG-4.2", f"depends on the randomness library {name}"


def allowed(subject, crate_name, relative_file):
    """Tell whether a subject may appear in one file of one crate."""
    return any(
        crate == crate_name and (file is None or file == relative_file)
        for crate, file in ALLOWED_PLACES[subject]
    )


def rust_files(crate):
    """Yield the Rust files of a crate, outside its build directory, in a stable order."""
    for path in sorted(crate.directory.rglob("*.rs")):
        if "target" not in path.relative_to(crate.directory).parts:
            yield path


def crate_violations(root, crate):
    """Return (path, line, column, message) for every violation of one crate."""
    found = []
    manifest = (crate.directory / "Cargo.toml").relative_to(root).as_posix()
    for column, dependency in enumerate(crate.dependencies):
        for subject, rule, message in dependency_findings(dependency.name):
            if not allowed(subject, crate.name, "Cargo.toml"):
                found.append((manifest, 0, column, f"{rule}: {manifest} {message}"))
    for path in rust_files(crate):
        relative = path.relative_to(root).as_posix()
        within_crate = path.relative_to(crate.directory).as_posix()
        sequence = tokens(path.read_text(encoding="utf-8"))
        for column, (subject, line, rule, message) in enumerate(findings(sequence)):
            if not allowed(subject, crate.name, within_crate):
                found.append((relative, line, column, f"{rule}: {relative}:{line} {message}"))
    return found


def violations(root):
    """Return one message per boundary violation of the workspace at `root`, in a stable order."""
    _, crates = workspace.load(root)
    found = [violation for crate in crates for violation in crate_violations(root, crate)]
    return [message for *_, message in sorted(found)]


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    messages = violations(workspace.root_from_arguments(arguments))
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
