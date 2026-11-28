"""Read the Cargo workspace manifests that the checks of this directory inspect."""
import dataclasses
import pathlib
import tomllib

REPOSITORY_ROOT = pathlib.Path(__file__).resolve().parents[2]
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")


@dataclasses.dataclass(frozen=True)
class Dependency:
    """One direct dependency declared by a crate, after resolving `workspace = true`."""

    name: str
    specification: dict


@dataclasses.dataclass(frozen=True)
class Crate:
    """One member of the workspace."""

    name: str
    directory: pathlib.Path
    manifest: dict
    dependencies: tuple


def read_toml(path):
    """Parse one TOML file."""
    with open(path, "rb") as file:
        return tomllib.load(file)


def root_from_arguments(arguments):
    """Return the workspace root: `--root <path>` if given, the repository otherwise."""
    if len(arguments) == 2 and arguments[0] == "--root":
        return pathlib.Path(arguments[1]).resolve()
    return REPOSITORY_ROOT


def member_directories(root, root_manifest):
    """Expand the `members` globs of the workspace, minus `exclude`, in a stable order."""
    workspace = root_manifest.get("workspace", {})
    excluded = {(root / pattern).resolve() for pattern in workspace.get("exclude", [])}
    directories = set()
    for pattern in workspace.get("members", []):
        for directory in root.glob(pattern):
            if (directory / "Cargo.toml").is_file() and directory.resolve() not in excluded:
                directories.add(directory.resolve())
    return sorted(directories)


def dependency_tables(manifest):
    """Yield every dependency table of a manifest, target-specific tables included."""
    for table in DEPENDENCY_TABLES:
        yield manifest.get(table, {})
    for target in manifest.get("target", {}).values():
        for table in DEPENDENCY_TABLES:
            yield target.get(table, {})


def resolve(key, specification, workspace_dependencies):
    """Turn one dependency entry into a `Dependency`, following `workspace = true`."""
    if isinstance(specification, str):
        specification = {"version": specification}
    if specification.get("workspace") is True:
        inherited = workspace_dependencies.get(key, {})
        if isinstance(inherited, str):
            inherited = {"version": inherited}
        specification = {**inherited, **specification}
    return Dependency(specification.get("package", key), specification)


def load(root):
    """Return the root manifest and the members of the workspace at `root`."""
    root_manifest = read_toml(root / "Cargo.toml")
    workspace_dependencies = root_manifest.get("workspace", {}).get("dependencies", {})
    crates = []
    for directory in member_directories(root, root_manifest):
        manifest = read_toml(directory / "Cargo.toml")
        dependencies = tuple(
            resolve(key, specification, workspace_dependencies)
            for table in dependency_tables(manifest)
            for key, specification in table.items()
        )
        crates.append(Crate(manifest["package"]["name"], directory, manifest, dependencies))
    return root_manifest, crates
