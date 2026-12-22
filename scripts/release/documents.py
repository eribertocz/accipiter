"""The bill of materials and `NOTICES` of one archive (CIN-4.8 items 1 and 2).

Neither holds a time, a serial number or a path of the machine, so the same commit gives the
same bytes.
"""
import json

PROGRAMS = ("accipiter", "accipiter-worker")
LICENSE = "Apache-2.0"
RULE = "=" * 80


def entry(kind, name, version, license_expression, purl=None):
    """Return one component of the bill of materials."""
    found = {"type": kind, "name": name, "version": version,
             "licenses": [{"expression": license_expression}]}
    if purl:
        found["purl"] = purl
    return found


def bill(version, components):
    """Return the CycloneDX 1.5 bill of the two programs and of every component, as text."""
    listed = [entry("application", program, version, LICENSE) for program in PROGRAMS]
    listed += [entry("library", component.name, component.version, component.license,
                     component.purl) for component in components]
    document = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {"component": {"type": "application", "name": "accipiter",
                                   "version": version}},
        "components": listed,
    }
    return json.dumps(document, indent=2, ensure_ascii=False) + "\n"


def notices(version, components):
    """Return `NOTICES`: every component with its license, then each license text once, under the
    names of the components it belongs to."""
    lines = [f"Accipiter {version} is licensed under {LICENSE}; its text is in LICENSE.",
             "Its programs hold the following third-party components.", ""]
    owners = {}
    for component in components:
        name = f"{component.name} {component.version}"
        lines.append(f"{name}: {component.license}")
        for text in component.texts:
            owners.setdefault(text, []).append(name)
    parts = ["\n".join(lines) + "\n"]
    for text, names in owners.items():
        parts.append(f"\n{RULE}\n{chr(10).join(names)}\n{RULE}\n\n{text}")
    return "".join(parts)
