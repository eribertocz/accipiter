"""Check `dependency-graph`: the dependencies between crates follow ENG-2 (ENG-2.1 to ENG-2.5).

The allowed edges are those of the ENG-2 diagram of `spec/architecture/components.md`:

    contracts <- ports <- { components }        contracts <- ports <- core
    core <- { doors }                           core <- { http, functions } <- { door-api, door-mcp }
    { all } <- program
    worker <- executor-duckdb (the worker binary uses the executor)
    contracts, ports <- conformance (ENG-2.8: the suite runner)
    { any shipped library } <- benchmarks (ENG-2.8: the measurements)
    windows-acl <- storage (Windows targets only)

`accipiter-windows-acl` is not a component (ENG-2.4): it depends on no crate of the workspace,
and only `accipiter-storage` depends on it, in a dependency table of the Windows targets only.

The table lists the crates of the workspace only. A crate of the diagram that has no code yet,
such as the jobs, the ClickHouse executor or the SQL door, is not a crate of
the workspace (audit of 2026-12-14, F-31): the version that adds it adds it back here, in
`COMPONENTS`, `DOORS` or its own entry, with its edges.

Every edge between workspace crates that the diagram does not draw fails, and so does every cycle.
Only `accipiter-semantic` may depend on `menura-core`.
"""
import sys

import workspace

CONTRACTS = "accipiter-contracts"
PORTS = "accipiter-ports"
CORE = "accipiter-core"
SEMANTIC = "accipiter-semantic"
MENURA = "menura-core"
COMPONENTS = frozenset(
    f"accipiter-{name}"
    for name in (
        "identity", "session", "semantic", "catalog", "limits", "cache", "receipt", "audit",
        "storage", "executor-duckdb",
    )
)
DOORS = frozenset({"accipiter-door-api", "accipiter-door-mcp"})
# What the API and MCP doors share (ENG-1.6), and the SQL door may not depend on (ENG-2.3).
SHARED_BY_DOORS = frozenset({"accipiter-http", "accipiter-functions"})
PROGRAM = "accipiter-program"
WORKER = "accipiter-worker"
CONFORMANCE = "accipiter-conformance"
BENCHMARKS = "accipiter-benchmarks"
STORAGE = "accipiter-storage"
WINDOWS_ACL = "accipiter-windows-acl"
WINDOWS_TARGETS = frozenset({"cfg(windows)", 'cfg(target_os = "windows")'})
SHIPPED_LIBRARIES = frozenset({CONTRACTS, PORTS, CORE}) | COMPONENTS | SHARED_BY_DOORS | DOORS
ALLOWED = {
    CONTRACTS: frozenset(),
    PORTS: frozenset({CONTRACTS}),
    CORE: frozenset({CONTRACTS, PORTS}),
    PROGRAM: SHIPPED_LIBRARIES,
    WORKER: frozenset({"accipiter-executor-duckdb"}),
    **{component: frozenset({CONTRACTS, PORTS}) for component in COMPONENTS},
    **{shared: frozenset({CORE, CONTRACTS}) for shared in SHARED_BY_DOORS},
    **{door: frozenset({CORE, CONTRACTS}) | SHARED_BY_DOORS for door in DOORS},
    CONFORMANCE: frozenset({CONTRACTS, PORTS}),
    BENCHMARKS: SHIPPED_LIBRARIES,
    WINDOWS_ACL: frozenset(),
}
ALLOWED[STORAGE] = frozenset({CONTRACTS, PORTS, WINDOWS_ACL})


def edge_violation(source, target):
    """Return the message for an edge between workspace crates, or None if ENG-2 allows it."""
    if source not in ALLOWED:
        return None
    if target in ALLOWED[source]:
        return None
    if target == WINDOWS_ACL:
        return f"ENG-2.4: {source} depends on {WINDOWS_ACL}; only {STORAGE} may"
    if source == WINDOWS_ACL:
        return f"ENG-2.4: {WINDOWS_ACL} depends on {target}; it depends on no crate of the workspace"
    if source in DOORS:
        return (f"ENG-2.3: {source} depends on {target}; a door depends only on core and contracts, "
                "and the API and MCP doors also on http and functions")
    if source in SHARED_BY_DOORS:
        return f"ENG-2.3: {source} depends on {target}; it depends only on core and contracts"
    if source == CORE:
        return f"ENG-2.2: {source} depends on {target}; core depends only on contracts and ports"
    if source in COMPONENTS and target in COMPONENTS:
        return f"ENG-2.4: {source} depends on {target}; components do not depend on each other"
    return f"ENG-2.1: {source} depends on {target}, an edge the ENG-2 diagram does not draw"


def declared_outside_windows(manifest, name):
    """Whether `manifest` declares `name` in a dependency table that is not for Windows only."""
    tables = [manifest.get(table, {}) for table in workspace.DEPENDENCY_TABLES]
    for target, specification in manifest.get("target", {}).items():
        if target not in WINDOWS_TARGETS:
            tables.extend(specification.get(table, {}) for table in workspace.DEPENDENCY_TABLES)
    return any(name in table for table in tables)


def find_cycles(graph):
    """Return each cycle of the graph once, as a list of crate names, in a stable order."""
    cycles, state = [], {}

    def visit(node, path):
        state[node] = "open"
        path.append(node)
        for target in sorted(graph.get(node, ())):
            if state.get(target) == "open":
                cycles.append(path[path.index(target):] + [target])
            elif target not in state:
                visit(target, path)
        path.pop()
        state[node] = "closed"

    for node in sorted(graph):
        if node not in state:
            visit(node, [])
    return cycles


def violations(root):
    """Return one message per violation of ENG-2 in the workspace at `root`."""
    _, crates = workspace.load(root)
    members = {crate.name for crate in crates}
    graph, messages = {}, []
    for crate in crates:
        if crate.name not in ALLOWED:
            messages.append(f"ENG-2.1: {crate.name} is not a crate of the ENG-2 table")
        names = sorted({dependency.name for dependency in crate.dependencies})
        if MENURA in names and crate.name != SEMANTIC:
            messages.append(f"ENG-2.5: {crate.name} depends on {MENURA}; only {SEMANTIC} may")
        graph[crate.name] = [name for name in names if name in members]
        for target in graph[crate.name]:
            message = edge_violation(crate.name, target)
            if message:
                messages.append(message)
        if crate.name == STORAGE and declared_outside_windows(crate.manifest, WINDOWS_ACL):
            messages.append(
                f"ENG-2: {STORAGE} depends on {WINDOWS_ACL} outside the Windows targets"
            )
    for cycle in find_cycles(graph):
        messages.append("ENG-2.1: dependency cycle " + " -> ".join(cycle))
    return messages


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    messages = violations(workspace.root_from_arguments(arguments))
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
