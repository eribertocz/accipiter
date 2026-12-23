"""Unit tests of the version check of the contract schemas (CON-1.4, CON-1.5)."""
import copy
import json
import pathlib
import tempfile
import unittest

import check_contract_versions
from check_contract_versions import REPOSITORY_ROOT, violations

NAME = "job"


def schema(version, properties=None, required=None):
    """An invented schema of contract version `version`."""
    return {
        "$id": f"https://accipiter.example/contracts/{NAME}/{version}",
        "type": "object",
        "required": required or ["contract", "contract_version", "state"],
        "properties": properties
        or {
            "contract": {"const": "accipiter.job"},
            "contract_version": {"type": "string"},
            "state": {"enum": ["queued", "running"]},
            "note": {"type": "string"},
        },
    }


def example(version):
    """An invented example of contract version `version`."""
    return {"contract": "accipiter.job", "contract_version": version, "state": "queued"}


def check(old, new, example_version=None):
    """The violations of going from schema `old` to schema `new`."""
    version = example_version or new["$id"].rsplit("/", 1)[-1]
    return violations({NAME: old}, {NAME: new}, {NAME: example(version)})


def with_property(base, name, value, required=False):
    """`base` with one more property, required or not."""
    changed = copy.deepcopy(base)
    changed["properties"][name] = value
    if required:
        changed["required"].append(name)
    return changed


class ContractVersionTests(unittest.TestCase):
    """CON-1.4 and CON-1.5."""

    def con_1_5_unchanged_schema_passes(self):
        """A schema equal to its base needs nothing."""
        self.assertEqual(check(schema("1.0.0"), schema("1.0.0")), [])

    def con_1_5_change_without_version_change_fails(self):
        """A schema changed without a version change fails."""
        new = schema("1.0.0")
        new["title"] = "Another title"
        self.assertEqual(
            check(schema("1.0.0"), new),
            ["CON-1.4: job: the schema changed but its version did not increase"],
        )

    def con_1_5_version_decrease_fails(self):
        """A version that goes down is not a version change."""
        new = with_property(schema("0.9.0"), "extra", {"type": "string"})
        self.assertEqual(len(check(schema("1.0.0"), new)), 1)

    def con_1_5_new_required_field_with_minor_bump_fails(self):
        """A new required field and only a minor bump fails."""
        new = with_property(schema("1.1.0"), "extra", {"type": "string"}, required=True)
        self.assertEqual(
            check(schema("1.0.0"), new),
            ["CON-1.5: job: this change requires a new major version"],
        )

    def con_1_5_new_required_field_with_major_bump_passes(self):
        """A new required field with a major bump passes."""
        new = with_property(schema("2.0.0"), "extra", {"type": "string"}, required=True)
        self.assertEqual(check(schema("1.0.0"), new), [])

    def con_1_5_new_optional_field_with_minor_bump_passes(self):
        """A new optional field with a minor bump passes."""
        new = with_property(schema("1.1.0"), "extra", {"type": "string"})
        self.assertEqual(check(schema("1.0.0"), new), [])

    def con_1_5_new_optional_field_with_patch_bump_fails(self):
        """A new optional field needs at least a minor bump."""
        new = with_property(schema("1.0.1"), "extra", {"type": "string"})
        self.assertEqual(
            check(schema("1.0.0"), new),
            ["CON-1.5: job: this change requires a new minor version"],
        )

    def con_1_5_removed_property_needs_a_major_bump(self):
        """Removing a property requires a new major version."""
        new = schema("1.1.0")
        del new["properties"]["note"]
        self.assertEqual(
            check(schema("1.0.0"), new),
            ["CON-1.5: job: this change requires a new major version"],
        )

    def con_1_5_narrowed_type_needs_a_major_bump(self):
        """Narrowing an enum or a type, or adding a constraint, requires a new major version."""
        narrowed_enum = with_property(schema("1.1.0"), "state", {"enum": ["queued"]})
        constrained = with_property(schema("1.1.0"), "note", {"type": "string", "minLength": 3})
        for new in (narrowed_enum, constrained):
            self.assertEqual(
                check(schema("1.0.0"), new),
                ["CON-1.5: job: this change requires a new major version"],
            )

    def con_1_5_widened_type_needs_a_minor_bump(self):
        """Widening an enum or a type is not a breaking change."""
        widened_enum = with_property(schema("1.1.0"), "state", {"enum": ["queued", "running", "x"]})
        nullable = with_property(schema("1.1.0"), "note", {"type": ["string", "null"]})
        for new in (widened_enum, nullable):
            self.assertEqual(check(schema("1.0.0"), new), [])

    def con_1_5_annotation_change_needs_only_a_new_version(self):
        """A change of an annotation passes with a patch bump."""
        new = schema("1.0.1")
        new["title"] = "Another title"
        self.assertEqual(check(schema("1.0.0"), new), [])

    def con_1_5_example_must_carry_the_new_version(self):
        """The example of a changed schema carries its new version."""
        new = with_property(schema("1.1.0"), "extra", {"type": "string"})
        self.assertEqual(
            check(schema("1.0.0"), new, example_version="1.0.0"),
            ["CON-1.4: job: the example's contract_version is not 1.1.0"],
        )

    def con_1_5_new_schema_needs_a_matching_example(self):
        """A schema that is not on the base branch needs an example of its version."""
        self.assertEqual(violations({}, {NAME: schema("1.0.0")}, {NAME: example("1.0.0")}), [])
        self.assertEqual(len(violations({}, {NAME: schema("1.0.0")}, {})), 1)

    def con_1_5_a_contract_not_served_changes_without_a_new_version(self):
        """Any change of a contract nobody received passes, and only with its name in the list."""
        old, new = schema("1.0.0"), with_property(schema("1.0.0"), "extra", {}, required=True)
        del new["properties"]["note"]
        documents = {NAME: old}, {NAME: new}, {NAME: example("1.0.0")}
        self.assertEqual(violations(*documents, {NAME}), [])
        self.assertEqual(len(violations(*documents, {"another"})), 1)

    def con_1_4_a_contract_not_served_keeps_a_matching_example(self):
        """The example of a contract nobody received still has the version of its schema."""
        new = with_property(schema("1.0.0"), "extra", {"type": "string"})
        self.assertEqual(
            violations({NAME: schema("1.0.0")}, {NAME: new}, {NAME: example("1.1.0")}, {NAME}),
            ["CON-1.4: job: the example's contract_version is not 1.0.0"],
        )

    def con_1_5_the_contracts_not_served_are_those_of_the_shared_list(self):
        """The names of the list are schemas of this repository."""
        not_served = check_contract_versions.read_not_served(REPOSITORY_ROOT)
        schemas = REPOSITORY_ROOT / check_contract_versions.SCHEMAS
        for name in not_served:
            self.assertTrue((schemas / f"{name}.schema.json").exists(), name)

    def con_1_5_the_shared_list_is_read_without_the_owner_of_its_names(self):
        """The names of the list are those of the schemas, whatever contracts it holds."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            lists = root / check_contract_versions.AHEAD
            lists.parent.mkdir(parents=True)
            document = {"not_served": {"accipiter.job": "0.11.0"}, "one_minor_ahead": {}}
            lists.write_text(json.dumps(document), encoding="utf-8")
            self.assertEqual(check_contract_versions.read_not_served(root), {"job"})

    def con_1_5_real_schemas_pass_against_head(self):
        """The schemas of this repository, compared with themselves, pass."""
        self.assertEqual(check_contract_versions.check_repository(REPOSITORY_ROOT, "HEAD"), [])


if __name__ == "__main__":
    unittest.main()
