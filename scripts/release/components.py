"""The components compiled into the programs of one platform, with their license texts (CIN-4.8).

They come from two places: the crates, from `cargo cyclonedx` for the target of the platform and
the sources that `cargo metadata` locates; and `delivery/components.toml`, for what `Cargo.lock`
does not name: what DuckDB embeds and the standard libraries. A component without a license, or
without a license text, fails the release.
"""
import dataclasses
import html.parser
import json
import pathlib
import re
import tomllib

from commands import ROOT, ReleaseError, output_of

PROGRAM_CRATES = ("accipiter-program", "accipiter-worker")
DECLARED = pathlib.Path("delivery") / "components.toml"
ENGINE_CRATE = "libduckdb-sys"
ENGINE_SOURCES = "duckdb-sources"
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
APACHE = "Apache-2.0"
WORKSPACE_PURL = "download_url=file://"


@dataclasses.dataclass(frozen=True)
class Component:
    """One component: what the bill of materials states and the texts that `NOTICES` holds."""

    name: str
    version: str
    license: str
    purl: str | None
    texts: tuple[str, ...]


class PageText(html.parser.HTMLParser):
    """The text of an HTML page, without its tags."""

    def __init__(self):
        """Start with no text."""
        super().__init__()
        self.parts = []

    def handle_data(self, data):
        """Keep a piece of text."""
        self.parts.append(data)


def read_text(path):
    """Return a license text with LF line ends; the text of the page when it is HTML."""
    text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n")
    if path.suffix == ".html":
        page = PageText()
        page.feed(text)
        text = re.sub(r"\n\s*\n+", "\n\n", "".join(page.parts))
    return text.strip("\n") + "\n"


def license_files(directory):
    """Return the license files of one directory, sorted by name; `LICENSES/` is not read."""
    return sorted(path for path in directory.iterdir()
                  if LICENSE_FILE.match(path.name) and path.is_file())


def allows_apache(expression):
    """Whether Apache-2.0 alone meets an SPDX expression that is a plain choice."""
    choices = expression.replace("/", " OR ").replace("(", "").replace(")", "").split(" OR ")
    return " AND " not in expression and APACHE in [choice.strip() for choice in choices]


def crate_texts(package, root):
    """Return the license texts of a crate: those of its directory; for a crate taken by git,
    those of the nearest directory above it; else the Apache-2.0 text when its license is that."""
    directory = pathlib.Path(package["manifest_path"]).parent
    candidates = [directory]
    if (package["source"] or "").startswith("git+"):
        above = []
        for parent in directory.parents:
            above.append(parent)
            if (parent / ".git").exists() or parent.parent.parent.name == "checkouts":
                break
        candidates += above
    for candidate in candidates:
        found = license_files(candidate)
        if found:
            return tuple(read_text(path) for path in found)
    if allows_apache(package["license"] or ""):
        return (read_text(root / "LICENSE"),)
    raise ReleaseError(f"CIN-4.8: {package['name']} {package['version']} has no license text")


def packages(target):
    """Return the packages of the workspace for a target, by name and version."""
    metadata = json.loads(output_of(["cargo", "metadata", "--locked", "--format-version", "1",
                                     "--filter-platform", target]))
    return {(package["name"], package["version"]): package for package in metadata["packages"]}


def cargo_bills(target, root=ROOT):
    """Return the `cargo cyclonedx` documents of the two programs for a target.

    `cargo cyclonedx` writes one document beside every manifest of the workspace; they are all
    removed again.
    """
    name = f"release-{target}"
    try:
        output_of(["cargo", "cyclonedx", "--quiet", "--format", "json", "--spec-version", "1.5",
                   "--target", target, "--no-build-deps", "--override-filename", name])
        return [json.loads((root / "crates" / crate / f"{name}.json").read_text(encoding="utf-8"))
                for crate in PROGRAM_CRATES]
    finally:
        for path in (root / "crates").glob(f"*/{name}.json"):
            path.unlink()


def license_expression(entry):
    """Return the SPDX expression of a component of `cargo cyclonedx`."""
    choices = [choice.get("expression") or choice.get("license", {}).get("id")
               for choice in entry.get("licenses", [])]
    if not choices or None in choices:
        raise ReleaseError(f"CIN-4.8: {entry['name']} {entry['version']} has no SPDX license")
    return " AND ".join(f"({choice})" if len(choices) > 1 else choice for choice in choices)


def crate_components(bills, located, root):
    """Return the third-party crates of the bills, without the crates of the workspace."""
    found = {}
    for entry in (entry for bill in bills for entry in bill["components"]):
        key = (entry["name"], entry["version"])
        if key in found or WORKSPACE_PURL in entry.get("purl", ""):
            continue
        found[key] = Component(*key, license_expression(entry), entry.get("purl"),
                               crate_texts(located[key], root))
    return list(found.values())


def check_engine_directories(declared, sources):
    """Fail when `third_party/` of the DuckDB sources holds a directory that is not declared."""
    known = set(declared["not_compiled"])
    known |= {entry["directory"] for entry in declared["component"] if "directory" in entry}
    present = {path.name for path in (sources / "third_party").iterdir() if path.is_dir()}
    if known != present:
        names = ", ".join(sorted(known ^ present))
        raise ReleaseError(f"CIN-4.8: {DECLARED} and third_party/ of DuckDB differ: {names}")


def declared_components(platform, located, root):
    """Return the components of `delivery/components.toml` that the platform holds."""
    declared = tomllib.loads((root / DECLARED).read_text(encoding="utf-8"))
    engine = next(package for (name, _), package in located.items() if name == ENGINE_CRATE)
    sources = pathlib.Path(engine["manifest_path"]).parent / ENGINE_SOURCES
    check_engine_directories(declared, sources)
    sysroot = pathlib.Path(output_of(["rustc", "--print", "sysroot"]).strip())
    roots = {"duckdb": sources, "rust": sysroot / "share" / "doc" / "rust",
             "delivery": root / "delivery"}
    versions = {"duckdb": engine_version(root),
                "rust": output_of(["rustc", "--version"]).split()[1]}
    found = []
    for entry in declared["component"]:
        if platform.system not in entry.get("systems", [platform.system]):
            continue
        paths = [text.split(":", 1) for text in entry["texts"]]
        texts = tuple(read_text(roots[name] / path) for name, path in paths)
        version = entry.get("version", "{duckdb}").format(**versions)
        found.append(Component(entry["name"], version, entry["license"], None, texts))
    return found


def engine_version(root):
    """Return the DuckDB version of the signed extensions, from `extensions.pins`."""
    pins = root / "crates" / "accipiter-executor-duckdb" / "extensions.pins"
    versions = set(re.findall(r"duckdb\.org/v([0-9.]+)/", pins.read_text(encoding="utf-8")))
    if len(versions) != 1:
        raise ReleaseError("CIN-4.8: extensions.pins names no single DuckDB version")
    return versions.pop()


def components(platform, root=ROOT):
    """Return every third-party component of the programs of the platform, sorted by name."""
    located = packages(platform.rust_target)
    crates = crate_components(cargo_bills(platform.rust_target, root), located, root)
    found = crates + declared_components(platform, located, root)
    return sorted(found, key=lambda component: (component.name, component.version))
