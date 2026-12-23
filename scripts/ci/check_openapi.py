"""Check the API description `spec/doors/api/openapi.yaml` against the code (API-8.2, TEC-5.2).

It fails when a route of the table of `accipiter-door-api` is not an operation of the
description or the reverse; when its `since` differs from `x-accipiter-since`, its `operation`
from `operationId`, its `scopes` from `x-accipiter-scopes` (same scopes, same order, IDN-11.3,
API-2.11) or its `query_parameters` from the parameters `in: query` of the operation (API-2.5),
except that the `since` and the query parameters of an operation later than the `version` of the
workspace `Cargo.toml`, both in the code and in the description, are not compared, since no
version serves it yet and its contract may be written before its code;
when a path is outside
`/v1/`, other than `/.well-known/...`, `/healthz` and `/readyz` (API-1.2); when an `example` or
`examples` value does not validate against its schema, with `$ref` resolved; and when, against the
description of the base branch, a change under `/v1` breaks a client (API-1.2): a removed path or
operation, a removed output property, a newly required input, or a changed `type`. An operation
whose `x-accipiter-since` in the base description is later than the `version` of the workspace
`Cargo.toml` of the base branch, the last released version, has no existing client: its inputs and
outputs may change until it is released (API-1.2).

Usage: check_openapi.py <git revision of the base branch>. The route table is printed by the
example `routes` of `accipiter-door-api`.
"""
import collections
import json
import pathlib
import subprocess
import sys
import tomllib
import urllib.parse

import jsonschema
import referencing
import referencing.exceptions
import referencing.jsonschema
import yaml

import workspace

DESCRIPTION_PATH = "spec/doors/api/openapi.yaml"
METHODS = ("get", "put", "post", "delete", "options", "head", "patch", "trace")
PATH_PREFIXES = ("/v1/", "/.well-known/")
UNVERSIONED_PATHS = frozenset({"/healthz", "/readyz"})
SCHEMA_MAPS = frozenset({"properties", "patternProperties", "$defs", "dependentSchemas"})
SCHEMA_LISTS = frozenset({"allOf", "anyOf", "oneOf", "prefixItems"})
SCHEMA_SINGLES = frozenset({"items", "not", "if", "then", "else", "additionalProperties",
                            "contains", "propertyNames", "unevaluatedProperties",
                            "unevaluatedItems"})
SPECIFICATION = referencing.jsonschema.DRAFT202012
PRINT_ROUTES = ("cargo", "run", "--locked", "-q", "-p", "accipiter-door-api", "--example", "routes")


class CheckError(Exception):
    """An input of the check cannot be read: the check fails without comparing."""


def load_description(text):
    """Parse an API description written in YAML."""
    try:
        description = yaml.safe_load(text)
    except yaml.YAMLError as error:
        raise CheckError(f"the API description is not valid YAML: {error}") from error
    if not isinstance(description, dict) or not isinstance(description.get("paths"), dict):
        raise CheckError("the API description has no `paths` object")
    return description


# One route of the printed table: what the code says of an operation.
Route = collections.namedtuple("Route", ("since", "operation", "scopes", "query_parameters"))


def parse_route(line):
    """Parse one printed route: return `((method, path), Route)`."""
    route = json.loads(line)
    key = (route["method"], route["path"])
    scopes, query_parameters = route["scopes"], route["query_parameters"]
    if not isinstance(scopes, list) or not isinstance(query_parameters, list):
        raise TypeError("scopes and query_parameters must be lists")
    return key, Route(route["since"], route["operation"], tuple(scopes),
                      tuple(sorted(query_parameters)))


def parse_routes(text):
    """Parse the printed route table: return `{(method, path): Route}`."""
    routes = {}
    for number, line in enumerate(text.splitlines(), start=1):
        if not line.strip():
            continue
        try:
            key, route = parse_route(line)
        except (ValueError, KeyError, TypeError) as error:
            raise CheckError(f"route table line {number} is not a route: {error}") from error
        if key in routes:
            raise CheckError(f"route table line {number} repeats {key[0]} {key[1]}")
        routes[key] = route
    return routes


def operations(description):
    """Return `{(method, path): operation}` for every operation of the description."""
    return {
        (method, path): operation
        for path, item in description["paths"].items()
        if isinstance(item, dict)
        for method, operation in item.items()
        if method in METHODS
    }


def described_route(path, method, description):
    """What the description says of one operation, as a `Route`."""
    item = description["paths"][path]
    operation = item[method]
    query_parameters = sorted(
        name for location, name in parameters(item, operation, description) if location == "query"
    )
    return Route(str(operation.get("x-accipiter-since")), operation.get("operationId"),
                 tuple(operation.get("x-accipiter-scopes") or ()), tuple(query_parameters))


def route_differences(method, path, code, described, version):
    """The messages for the fields of one route that differ between code and description.

    While the route is later than the workspace version `version` on both sides, its `since` and
    its query parameters may differ: its contract is written before its code.
    """
    where = f"route {method} {path}"
    messages = []
    written_first = is_later(code.since, version) and is_later(described.since, version)
    if not written_first and code.since != described.since:
        messages.append(f"API-8.2: {where} is since {code.since} in the code "
                        f"and since {described.since} in the description")
    if code.operation != described.operation:
        messages.append(f"API-8.2: {where} is operation {code.operation} in the code "
                        f"and {described.operation} in the description")
    if code.scopes != described.scopes:
        messages.append(f"API-2.11: {where} has scopes {list(code.scopes)} in the code "
                        f"and {list(described.scopes)} in x-accipiter-scopes")
    if not written_first and code.query_parameters != described.query_parameters:
        messages.append(f"API-2.5: {where} has query parameters {list(code.query_parameters)} "
                        f"in the code and {list(described.query_parameters)} in the description")
    return messages


def table_violations(routes, description, version):
    """Compare the route table with the operations of the description (API-8.2); `version` is the
    `version` of the workspace, as in `route_differences`."""
    described = operations(description)
    messages = [f"API-8.2: route {method} {path} of the code is not in the description"
                for method, path in routes if (method, path) not in described]
    for method, path in described:
        if (method, path) not in routes:
            messages.append(
                f"API-8.2: operation {method} {path} of the description is not in the route table"
            )
        else:
            messages.extend(route_differences(method, path, routes[(method, path)],
                                              described_route(path, method, description),
                                              version))
    return messages


def path_violations(description):
    """Every path is under `/v1/`, except `/.well-known/...`, `/healthz` and `/readyz` (API-1.2)."""
    return [
        f"API-1.2: path {path} is outside /v1/"
        for path in description["paths"]
        if not path.startswith(PATH_PREFIXES) and path not in UNVERSIONED_PATHS
    ]


def child(pointer, key):
    """The JSON pointer of a child of `pointer`, with the key escaped (RFC 6901)."""
    return f"{pointer}/" + str(key).replace("~", "~0").replace("/", "~1")


def resolve_local(node, description):
    """Follow `$ref` to `#/...` inside the description; return any other node unchanged."""
    seen = set()
    while isinstance(node, dict) and str(node.get("$ref", "")).startswith("#/"):
        if id(node) in seen:
            return node
        seen.add(id(node))
        target = description
        for segment in node["$ref"][2:].split("/"):
            segment = urllib.parse.unquote(segment).replace("~1", "/").replace("~0", "~")
            if not isinstance(target, dict) or segment not in target:
                return node
            target = target[segment]
        node = target
    return node


def object_examples(node, pointer, schema_pointer, description):
    """The `(value pointer, value, schema pointer)` of the examples of one object.

    In a Media Type or Parameter object (`description` given), `examples` maps names to Example
    objects; in a Schema object (`description` None), it is a list of values.
    """
    found = []
    if "example" in node:
        found.append((child(pointer, "example"), node["example"], schema_pointer))
    examples = node.get("examples")
    if description is None and isinstance(examples, list):
        found.extend((child(child(pointer, "examples"), index), value, schema_pointer)
                     for index, value in enumerate(examples))
    elif description is not None and isinstance(examples, dict):
        for name, example in examples.items():
            example = resolve_local(example, description)
            if isinstance(example, dict) and "value" in example:
                value_pointer = child(child(pointer, "examples"), name)
                found.append((value_pointer, example["value"], schema_pointer))
    return found


def walk_schema(schema, pointer, found):
    """Collect the examples written inside a schema and its subschemas."""
    if not isinstance(schema, dict):
        return
    found.extend(object_examples(schema, pointer, pointer, None))
    for key, value in schema.items():
        if key in SCHEMA_MAPS and isinstance(value, dict):
            for name, subschema in value.items():
                walk_schema(subschema, child(child(pointer, key), name), found)
        elif key in SCHEMA_LISTS and isinstance(value, list):
            for index, subschema in enumerate(value):
                walk_schema(subschema, child(child(pointer, key), index), found)
        elif key in SCHEMA_SINGLES:
            walk_schema(value, child(pointer, key), found)


def walk(node, pointer, description, found):
    """Collect the examples of a node that is not a schema, and of its descendants."""
    if isinstance(node, list):
        for index, item in enumerate(node):
            walk(item, child(pointer, index), description, found)
        return
    if not isinstance(node, dict):
        return
    if "schema" in node:
        found.extend(object_examples(node, pointer, child(pointer, "schema"), description))
    for key, value in node.items():
        if key in ("example", "examples") or str(key).startswith("x-"):
            continue
        if key == "schema":
            walk_schema(value, child(pointer, key), found)
        elif key == "schemas" and pointer == "/components" and isinstance(value, dict):
            for name, schema in value.items():
                walk_schema(schema, child(child(pointer, key), name), found)
        else:
            walk(value, child(pointer, key), description, found)


def retrieve(uri):
    """Read a schema that a relative `$ref` names, from the file next to the description."""
    parsed = urllib.parse.urlparse(uri)
    if parsed.scheme != "file":
        raise referencing.exceptions.NoSuchResource(ref=uri)
    path = pathlib.Path(urllib.parse.unquote(parsed.path))
    try:
        text = path.read_text(encoding="utf-8")
        contents = json.loads(text) if path.suffix == ".json" else yaml.safe_load(text)
    except (OSError, ValueError, yaml.YAMLError) as error:
        raise referencing.exceptions.NoSuchResource(ref=uri) from error
    return referencing.Resource.from_contents(contents, default_specification=SPECIFICATION)


def validation_errors(registry, uri, value, schema_pointer):
    """The messages of validating one value against the schema at `schema_pointer`."""
    fragment = urllib.parse.quote(schema_pointer, safe="/~")
    validator = jsonschema.Draft202012Validator({"$ref": f"{uri}#{fragment}"}, registry=registry)
    try:
        return sorted(error.message for error in validator.iter_errors(value))
    except referencing.exceptions.Unresolvable as error:
        return [f"reference {error.ref} cannot be resolved"]


def example_violations(description, location):
    """Every example validates against its schema; `location` is the file of the description."""
    uri = pathlib.Path(location).resolve().as_uri()
    resource = referencing.Resource(contents=description, specification=SPECIFICATION)
    registry = referencing.Registry(retrieve=retrieve).with_resource(uri, resource)
    found, messages = [], []
    walk(description, "", description, found)
    for value_pointer, value, schema_pointer in sorted(found, key=lambda item: item[0]):
        errors = validation_errors(registry, uri, value, schema_pointer)
        if errors:
            messages.append(
                f"API-8.2: example at {value_pointer} does not validate against its schema: "
                + "; ".join(errors)
            )
    return messages


def qualified(name, key):
    """The dotted name of a property inside `name`; `[]` stands for the items of an array."""
    return f"{name}.{key}" if name else str(key)


def schema_breaks(base, head, side, label, name, messages, seen):
    """Compare two schemas of the same input (`side` "input") or output (`side` "output")."""
    base, head = resolve_local(base, side.base), resolve_local(head, side.head)
    if not isinstance(base, dict) or not isinstance(head, dict) or (id(base), id(head)) in seen:
        return
    seen.add((id(base), id(head)))
    prefix = f"API-1.2: {label}:"
    if "type" in base and "type" in head and base["type"] != head["type"]:
        subject = f"type of {name}" if name else "type"
        messages.append(f"{prefix} {subject} changed from {base['type']} to {head['type']}")
    base_properties = base.get("properties") if isinstance(base.get("properties"), dict) else {}
    head_properties = head.get("properties") if isinstance(head.get("properties"), dict) else {}
    if side.kind == "output":
        messages.extend(f"{prefix} output property {qualified(name, key)} was removed"
                        for key in base_properties if key not in head_properties)
    else:
        required_before = set(base.get("required") or ())
        messages.extend(f"{prefix} input property {qualified(name, key)} is newly required"
                        for key in head.get("required") or () if key not in required_before)
    for key, value in base_properties.items():
        if key in head_properties:
            schema_breaks(value, head_properties[key], side, label, qualified(name, key),
                          messages, seen)
    schema_breaks(base.get("items"), head.get("items"), side, label, qualified(name, "[]"),
                  messages, seen)


# The two descriptions being compared, and whether a schema is an "input" or an "output".
Side = collections.namedtuple("Side", ("base", "head", "kind"))


def parameters(item, operation, description):
    """The parameters of an operation, by `(location, name)`, operation level first."""
    found = {}
    for node in list(operation.get("parameters") or ()) + list(item.get("parameters") or ()):
        node = resolve_local(node, description)
        if isinstance(node, dict):
            found.setdefault((node.get("in"), node.get("name")), node)
    return found


def parameter_breaks(base_pair, head_pair, side, where, messages):
    """A parameter that becomes required, or whose schema breaks, fails."""
    base = parameters(*base_pair, side.base)
    for key, head in parameters(*head_pair, side.head).items():
        before = base.get(key)
        label = f"{where} {key[0]} parameter {key[1]}"
        if head.get("required") and not (before and before.get("required")):
            messages.append(f"API-1.2: {label} is newly required")
        if before is not None:
            schema_breaks(before.get("schema"), head.get("schema"), side, label, "", messages,
                          set())


def content_breaks(base, head, side, label, messages):
    """Compare the schemas of the media types present in both bodies."""
    base_content = (base or {}).get("content") or {}
    head_content = (head or {}).get("content") or {}
    for media, base_media in base_content.items():
        if media in head_content and isinstance(base_media, dict):
            schema_breaks(base_media.get("schema"), (head_content[media] or {}).get("schema"),
                          side, f"{label} {media}", "", messages, set())


def operation_breaks(base_pair, head_pair, sides, where):
    """The breaking changes of one operation: parameters, request body, then responses."""
    messages, (inputs, outputs) = [], sides
    parameter_breaks(base_pair, head_pair, inputs, where, messages)
    base_body = resolve_local(base_pair[1].get("requestBody"), inputs.base)
    head_body = resolve_local(head_pair[1].get("requestBody"), inputs.head)
    if isinstance(head_body, dict) and head_body.get("required"):
        if not (isinstance(base_body, dict) and base_body.get("required")):
            messages.append(f"API-1.2: {where} request body is newly required")
    if isinstance(base_body, dict) and isinstance(head_body, dict):
        content_breaks(base_body, head_body, inputs, f"{where} request body", messages)
    head_responses = head_pair[1].get("responses") or {}
    for status, base_response in (base_pair[1].get("responses") or {}).items():
        if status in head_responses:
            content_breaks(resolve_local(base_response, outputs.base),
                           resolve_local(head_responses[status], outputs.head),
                           outputs, f"{where} response {status}", messages)
    return messages


def version_key(text):
    """The `(major, minor, patch)` of a version `MAJOR.MINOR.PATCH`, or `None` for another text."""
    parts = str(text).split(".")
    if len(parts) != 3 or not all(part.isdigit() for part in parts):
        return None
    return tuple(int(part) for part in parts)


def is_later(since, version):
    """Whether the version `since` is later than `version`; `False` when either does not read."""
    since, version = version_key(since), version_key(version)
    return since is not None and version is not None and since > version


def unreleased(operation, released):
    """Whether `operation` of the base description arrives after the version `released`.

    Such an operation has no existing client, so its inputs and outputs may change (API-1.2).
    Without a released version, or with a version that does not read, every operation counts as
    released.
    """
    return is_later(operation.get("x-accipiter-since"), released)


def compatibility_violations(base, head, released=None):
    """A change under `/v1` breaks no existing client (API-1.2).

    `released` is the `version` of the workspace `Cargo.toml` of the base branch: the inputs and
    outputs of an operation of the base whose `x-accipiter-since` is later are not compared.
    `$ref` inside the description is followed; a reference to another file is not.
    """
    sides = (Side(base, head, "input"), Side(base, head, "output"))
    messages = []
    for path, base_item in base["paths"].items():
        if not path.startswith("/v1/") or not isinstance(base_item, dict):
            continue
        head_item = head["paths"].get(path)
        if not isinstance(head_item, dict):
            messages.append(f"API-1.2: path {path} was removed")
            continue
        for method in METHODS:
            if method not in base_item:
                continue
            if method not in head_item:
                messages.append(f"API-1.2: operation {method} {path} was removed")
                continue
            if unreleased(base_item[method], released):
                continue
            messages.extend(operation_breaks((base_item, base_item[method]),
                                             (head_item, head_item[method]), sides,
                                             f"{method} {path}"))
    return messages


def violations(routes, description, base, location, version, released=None):
    """Return every violation of the check, in a fixed order; `version` as in
    `table_violations` and `released` as in `compatibility_violations`."""
    return (
        table_violations(routes, description, version)
        + path_violations(description)
        + example_violations(description, location)
        + compatibility_violations(base, description, released)
    )


def run(command):
    """Run a command from the repository root and return its standard output."""
    completed = subprocess.run(command, cwd=workspace.REPOSITORY_ROOT, capture_output=True,
                               text=True, check=False)
    if completed.returncode != 0:
        raise CheckError(f"{' '.join(command)} failed: {completed.stderr.strip()}")
    return completed.stdout


def print_route_table():
    """The route table of the code, printed by the example `routes` of `accipiter-door-api`."""
    return run(list(PRINT_ROUTES))


def workspace_version(text):
    """The `version` of `[workspace.package]` of a workspace `Cargo.toml` (API-1.2, API-8.2)."""
    try:
        manifest = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise CheckError(f"the workspace Cargo.toml is not valid TOML: {error}") from error
    version = manifest.get("workspace", {}).get("package", {}).get("version")
    if version_key(version) is None:
        raise CheckError("the workspace Cargo.toml has no version MAJOR.MINOR.PATCH")
    return version


def collect(revision):
    """Read the inputs of the check and return its violations."""
    location = workspace.REPOSITORY_ROOT / DESCRIPTION_PATH
    description = load_description(location.read_text(encoding="utf-8"))
    base = load_description(run(["git", "show", f"{revision}:{DESCRIPTION_PATH}"]))
    manifest = workspace.REPOSITORY_ROOT / "Cargo.toml"
    version = workspace_version(manifest.read_text(encoding="utf-8"))
    released = workspace_version(run(["git", "show", f"{revision}:Cargo.toml"]))
    routes = parse_routes(print_route_table())
    return violations(routes, description, base, location, version, released)


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    if len(arguments) != 1:
        print("usage: check_openapi.py <git revision of the base branch>", file=sys.stderr)
        return 2
    try:
        messages = collect(arguments[0])
    except (CheckError, OSError) as error:
        messages = [f"API-8.2: {error}"]
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
