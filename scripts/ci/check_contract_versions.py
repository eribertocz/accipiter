"""Check that every changed contract schema changes its version as it must (CON-1.4, CON-1.5).

For each schema under `spec/contracts/schemas/` that differs from the one on the base branch:

- the version at the end of its `$id` MUST change, and MUST increase;
- the `contract_version` of its example MUST equal that new version;
- removing a property, adding a required field or narrowing a type requires a new major
  version; adding an optional field requires at least a new minor version.

What counts as narrowing is decided conservatively: a change to a keyword that this check cannot
prove to be a widening (`type` or `enum` gaining values, a constraint removed, `required` losing
a name, `additionalProperties: false` removed) counts as narrowing. Annotations (`title`,
`description`, ...) need only a new version.

The schema of a contract that no function serves yet may change without a new version, and in any
way, because nobody ever received a document of it: only its `$id` and its example must agree.
Those contracts are the list `not_served` of `crates/accipiter-contracts/tests/contracts-ahead.json`,
which the tests of that crate read too, and which fail once the workspace reaches the version that
serves one of them.

Usage: check_contract_versions.py [--base <git ref>]. The base defaults to `origin/main`; the
schemas are compared with those of the merge base of `HEAD` and that ref.
"""
import json
import pathlib
import subprocess
import sys

REPOSITORY_ROOT = pathlib.Path(__file__).resolve().parents[2]
SCHEMAS = "spec/contracts/schemas"
EXAMPLES = "spec/contracts/examples"
SUFFIX = ".schema.json"
AHEAD = "crates/accipiter-contracts/tests/contracts-ahead.json"
OWNER = "accipiter."

NONE, PATCH, MINOR, MAJOR = 0, 1, 2, 3
LEVEL_NAMES = {PATCH: "a new version", MINOR: "a new minor version", MAJOR: "a new major version"}
ANNOTATIONS = {"title", "description", "$comment", "examples", "default", "deprecated"}
IGNORED = {"$id"}
MISSING = object()


def type_set(value):
    """The `type` keyword as a set; None when absent (every type)."""
    if value is MISSING:
        return None
    return set(value) if isinstance(value, list) else {value}


def enum_set(value):
    """The `enum` keyword as a set of JSON texts; None when absent (every value)."""
    if value is MISSING:
        return None
    return {json.dumps(item, sort_keys=True) for item in value}


def set_level(old, new):
    """The level of a change between two sets of allowed values (None means all values)."""
    if old == new:
        return NONE
    if new is None or (old is not None and old < new):
        return MINOR
    return MAJOR


def properties_level(old, new):
    """The level of a change of the `properties` keyword."""
    old = {} if old is MISSING else old
    new = {} if new is MISSING else new
    if set(old) - set(new):
        return MAJOR
    level = MINOR if set(new) - set(old) else NONE
    for name in set(old) & set(new):
        level = max(level, change_level(old[name], new[name]))
    return level


def additional_level(old, new):
    """The level of a change of `additionalProperties`: absent and `true` allow everything."""
    old = {} if old is MISSING or old is True else old
    new = {} if new is MISSING or new is True else new
    if old is False:
        return MINOR if new is not False else NONE
    if new is False:
        return MAJOR
    return change_level(old, new)


def keyword_level(key, old, new):
    """The level of a change of one keyword of a schema."""
    if key in ANNOTATIONS:
        return PATCH
    if key == "properties":
        return properties_level(old, new)
    if key == "required":
        added = set([] if new is MISSING else new) - set([] if old is MISSING else old)
        return MAJOR if added else MINOR
    if key == "type":
        return set_level(type_set(old), type_set(new))
    if key == "enum":
        return set_level(enum_set(old), enum_set(new))
    if key == "additionalProperties":
        return additional_level(old, new)
    if key == "items" and isinstance(old, dict) and isinstance(new, dict):
        return change_level(old, new)
    if new is MISSING:
        return MINOR
    return MAJOR


def change_level(old, new):
    """The version change that going from schema `old` to schema `new` requires."""
    if old == new:
        return NONE
    if not isinstance(old, dict) or not isinstance(new, dict):
        return MAJOR
    level = NONE
    for key in set(old) | set(new):
        before, after = old.get(key, MISSING), new.get(key, MISSING)
        if key not in IGNORED and before != after:
            level = max(level, keyword_level(key, before, after))
    return level


def schema_version(schema):
    """The version at the end of the `$id` of a schema, as three integers, or None."""
    text = str(schema.get("$id", "")).rsplit("/", 1)[-1]
    parts = text.split(".")
    if len(parts) != 3 or not all(part.isdigit() for part in parts):
        return None
    return tuple(int(part) for part in parts)


def bump_level(old, new):
    """The level of a version increase, or None if `new` is not greater than `old`."""
    if new <= old:
        return None
    if new[0] != old[0]:
        return MAJOR
    return MINOR if new[1] != old[1] else PATCH


def text(version):
    """A version as text."""
    return ".".join(str(part) for part in version)


def schema_violations(name, old, new, example, served):
    """The violations of one schema that differs from its base (`old` is None if it is new).

    `served` is whether a function serves the contract: before, no change needs a new version.
    """
    version = schema_version(new)
    if version is None:
        return [f"CON-1.1: {name}: the $id does not end with a version x.y.z"]
    messages = []
    if example is None or example.get("contract_version") != text(version):
        messages.append(f"CON-1.4: {name}: the example's contract_version is not {text(version)}")
    if old is None or not served:
        return messages
    old_version = schema_version(old)
    required = change_level(old, new)
    bump = bump_level(old_version, version) if old_version else MAJOR
    if bump is None:
        messages.append(f"CON-1.4: {name}: the schema changed but its version did not increase")
    elif bump < required:
        messages.append(f"CON-1.5: {name}: this change requires {LEVEL_NAMES[required]}")
    return messages


def violations(old_schemas, new_schemas, examples, not_served=frozenset()):
    """The violations of every schema that differs from its base. The first three arguments map
    names to JSON; `not_served` holds the names of the contracts no function serves yet."""
    messages = []
    for name in sorted(new_schemas):
        old = old_schemas.get(name)
        if old != new_schemas[name]:
            messages.extend(schema_violations(name, old, new_schemas[name], examples.get(name),
                                              name not in not_served))
    return messages


def read_directory(root, directory, suffix):
    """The JSON files of a directory of the working tree, by name without `suffix`."""
    return {
        path.name.removesuffix(suffix): json.loads(path.read_text(encoding="utf-8"))
        for path in sorted((root / directory).glob(f"*{suffix}"))
    }


def read_not_served(root):
    """The names of the contracts no function serves yet, without their owner."""
    lists = json.loads((root / AHEAD).read_text(encoding="utf-8"))
    return frozenset(contract.removeprefix(OWNER) for contract in lists["not_served"])


def git(root, *arguments):
    """The output of a git command run in `root`."""
    return subprocess.run(
        ["git", *arguments], cwd=root, capture_output=True, text=True, check=True
    ).stdout


def base_schemas(root, base):
    """The schemas at the merge base of `HEAD` and `base`, by name."""
    commit = git(root, "merge-base", "HEAD", base).strip()
    listing = git(root, "ls-tree", "--name-only", f"{commit}:{SCHEMAS}").split()
    return {
        file.removesuffix(SUFFIX): json.loads(git(root, "show", f"{commit}:{SCHEMAS}/{file}"))
        for file in listing
        if file.endswith(SUFFIX)
    }


def check_repository(root, base):
    """The violations of the working tree of `root` against `base`."""
    try:
        old = base_schemas(root, base)
    except subprocess.CalledProcessError as error:
        return [f"cannot read the schemas of {base}: {error.stderr.strip()}"]
    return violations(old, read_directory(root, SCHEMAS, SUFFIX),
                      read_directory(root, EXAMPLES, ".json"), read_not_served(root))


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    base = arguments[1] if len(arguments) == 2 and arguments[0] == "--base" else "origin/main"
    messages = check_repository(REPOSITORY_ROOT, base)
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
