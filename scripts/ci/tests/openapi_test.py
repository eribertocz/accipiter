"""Unit tests of the `openapi` check (API-8.2, API-1.2, TEC-5.2).

These tests need `PyYAML` and `jsonschema`, which `scripts/ci/requirements.txt` pins, and the Rust
toolchain, to print the real route table. `just openapi` runs them; `just test` does not, because
the `test` job installs neither.
"""
import copy
import unittest

import check_openapi
import workspace
from fixtures import fixture

DESCRIPTION = fixture("openapi", "description.yaml")
ROUTES = fixture("openapi", "routes.jsonl")
# The version of the invented workspace: every invented operation but `getThing`, since 0.4.0, is
# served at it.
VERSION = "0.3.0"
REAL_DESCRIPTION = workspace.REPOSITORY_ROOT / "spec" / "doors" / "api" / "openapi.yaml"


def invented():
    """The invented description and the route table that matches it."""
    description = check_openapi.load_description(DESCRIPTION.read_text(encoding="utf-8"))
    routes = check_openapi.parse_routes(ROUTES.read_text(encoding="utf-8"))
    return description, routes


def thing(description):
    """The output schema `Thing` of the invented description."""
    return description["components"]["schemas"]["Thing"]


class RouteTableTests(unittest.TestCase):
    """The route table of the code and the operations of the description are the same."""

    def api_8_2_matching_table_and_description_pass(self):
        """The invented table against its own description passes."""
        description, routes = invented()
        self.assertEqual(check_openapi.table_violations(routes, description, VERSION), [])

    def api_8_2_route_missing_from_the_description_fails(self):
        """A route of the code that the description lacks fails (endpoints.md case 2)."""
        description, routes = invented()
        routes[("delete", "/v1/things/{id}")] = routes[("get", "/v1/things/{id}")]
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            ["API-8.2: route delete /v1/things/{id} of the code is not in the description"],
        )

    def api_8_2_operation_missing_from_the_table_fails(self):
        """An operation of the description that the table lacks fails."""
        description, routes = invented()
        del routes[("get", "/healthz")]
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            ["API-8.2: operation get /healthz of the description is not in the route table"],
        )

    def api_8_2_different_since_fails(self):
        """A route whose version differs from `x-accipiter-since` fails."""
        description, routes = invented()
        routes[("post", "/v1/things")] = routes[("post", "/v1/things")]._replace(since="0.5.0")
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            [
                "API-8.2: route post /v1/things is since 0.5.0 in the code "
                "and since 0.3.0 in the description"
            ],
        )

    def api_8_2_different_operation_fails(self):
        """A route whose operation differs from `operationId` fails."""
        description, routes = invented()
        routes[("get", "/healthz")] = routes[("get", "/healthz")]._replace(operation="alive")
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            [
                "API-8.2: route get /healthz is operation alive in the code "
                "and healthz in the description"
            ],
        )

    def api_2_11_scopes_must_equal_x_accipiter_scopes(self):
        """A route whose scopes differ from `x-accipiter-scopes`, even only in order, fails."""
        description, routes = invented()
        key = ("post", "/v1/things")
        routes[key] = routes[key]._replace(scopes=("accipiter:discover", "accipiter:query"))
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            [
                "API-2.11: route post /v1/things has scopes "
                "['accipiter:discover', 'accipiter:query'] in the code and "
                "['accipiter:query', 'accipiter:discover'] in x-accipiter-scopes"
            ],
        )

    def api_2_11_missing_scope_fails(self):
        """A route that lists fewer scopes than the description fails."""
        description, routes = invented()
        key = ("get", "/v1/things/{id}")
        routes[key] = routes[key]._replace(scopes=())
        self.assertEqual(len(check_openapi.table_violations(routes, description, VERSION)), 1)

    def api_2_5_query_parameters_must_equal_the_description(self):
        """A route whose query parameters differ from the parameters `in: query` fails."""
        description, routes = invented()
        key = ("get", "/v1/things/{id}")
        routes[key] = routes[key]._replace(query_parameters=())
        self.assertEqual(
            check_openapi.table_violations(routes, description, "0.4.0"),
            [
                "API-2.5: route get /v1/things/{id} has query parameters [] in the code "
                "and ['detail'] in the description"
            ],
        )

    def later(self, version, **code):
        """The violations at the workspace version `version` when the code states `code` for
        `getThing`, since 0.4.0 in the description, with the query parameter `detail`."""
        description, routes = invented()
        key = ("get", "/v1/things/{id}")
        routes[key] = routes[key]._replace(**code)
        return check_openapi.table_violations(routes, description, version)

    def api_8_2_a_contract_may_differ_while_both_versions_are_later(self):
        """An operation that no version up to the workspace serves may differ in its version and
        its query parameters: its contract is written before its code."""
        self.assertEqual(self.later("0.3.0", since="0.5.0", query_parameters=("page",)), [])

    def api_8_2_a_contract_may_not_differ_once_one_version_is_not_later(self):
        """The difference fails as soon as the version of the code, of the description, or both,
        is the workspace version or earlier, or does not read."""
        since = "API-8.2: route get /v1/things/{id} is since %s in the code and since 0.4.0 "
        for version, code in (("0.4.0", "0.5.0"), ("0.3.0", "0.3.0"), ("0.10.0", "0.5.0"),
                              ("0.3.0", "next"), (None, "0.5.0")):
            with self.subTest(version=version, code=code):
                messages = self.later(version, since=code, query_parameters=("page",))
                self.assertEqual(messages, [
                    since % code + "in the description",
                    "API-2.5: route get /v1/things/{id} has query parameters ['page'] in the "
                    "code and ['detail'] in the description",
                ])

    def api_8_2_a_later_operation_keeps_its_operation_and_scopes(self):
        """The operation, the scopes, the method and the path of a later operation are compared
        as those of any other."""
        messages = self.later("0.3.0", since="0.5.0", operation="readThing", scopes=())
        self.assertEqual([message.split(":")[0] for message in messages], ["API-8.2", "API-2.11"])
        self.assertIn("is operation readThing in the code", messages[0])
        description, routes = invented()
        routes[("put", "/v1/things/{id}")] = routes.pop(("get", "/v1/things/{id}"))
        self.assertEqual(
            check_openapi.table_violations(routes, description, VERSION),
            ["API-8.2: route put /v1/things/{id} of the code is not in the description",
             "API-8.2: operation get /v1/things/{id} of the description is not in the route table"],
        )

    def api_8_2_route_line_without_scopes_fails(self):
        """A printed route without its scopes is not a route."""
        with self.assertRaises(check_openapi.CheckError):
            check_openapi.parse_routes('{"method":"get","path":"/healthz","since":"0.2.0"}')

    def api_8_2_duplicate_route_fails(self):
        """A route printed twice by the table fails."""
        with self.assertRaises(check_openapi.CheckError):
            check_openapi.parse_routes(ROUTES.read_text(encoding="utf-8") * 2)

    def api_8_2_path_outside_v1_fails(self):
        """A path outside `/v1/`, `/.well-known/`, `/healthz` and `/readyz` fails (API-1.2)."""
        description, _ = invented()
        description["paths"]["/v2/things"] = {}
        description["paths"]["/.well-known/keys"] = {}
        self.assertEqual(
            check_openapi.path_violations(description),
            ["API-1.2: path /v2/things is outside /v1/"],
        )


class ExampleTests(unittest.TestCase):
    """Every example of the description validates against its schema."""

    def api_8_2_valid_examples_pass(self):
        """The examples of the invented description, with `$ref` resolved, pass."""
        description, _ = invented()
        self.assertEqual(check_openapi.example_violations(description, DESCRIPTION), [])

    def api_8_2_media_example_not_matching_its_schema_fails(self):
        """A response `example` that breaks the referenced schema fails."""
        description, _ = invented()
        media = description["paths"]["/v1/things"]["post"]["responses"]["200"]["content"]
        media["application/json"]["example"] = {"id": "seven"}
        messages = check_openapi.example_violations(description, DESCRIPTION)
        self.assertEqual(len(messages), 1)
        self.assertTrue(messages[0].startswith(
            "API-8.2: example at /paths/~1v1~1things/post/responses/200/content/"
            "application~1json/example does not validate against its schema"
        ))

    def api_8_2_named_example_not_matching_its_schema_fails(self):
        """A request `examples` value without a required property fails."""
        description, _ = invented()
        body = description["paths"]["/v1/things"]["post"]["requestBody"]
        body["content"]["application/json"]["examples"]["small"]["value"] = {"colour": "red"}
        messages = check_openapi.example_violations(description, DESCRIPTION)
        self.assertEqual(len(messages), 1)
        self.assertIn("/examples/small ", messages[0])

    def api_8_2_schema_examples_not_matching_fail(self):
        """An item of a schema's `examples` list that breaks the schema fails."""
        description, _ = invented()
        thing(description)["examples"].append({"name": "lamp"})
        messages = check_openapi.example_violations(description, DESCRIPTION)
        self.assertEqual(len(messages), 1)
        self.assertIn("/components/schemas/Thing/examples/1 ", messages[0])

    def api_8_2_parameter_example_not_matching_fails(self):
        """A parameter `example` of the wrong type fails."""
        description, _ = invented()
        parameter = description["paths"]["/v1/things/{id}"]["get"]["parameters"][0]
        parameter["example"] = "seven"
        self.assertEqual(len(check_openapi.example_violations(description, DESCRIPTION)), 1)


class CompatibilityTests(unittest.TestCase):
    """A change under `/v1` breaks no existing client (API-1.2)."""

    def setUp(self):
        self.base, _ = invented()
        self.head = copy.deepcopy(self.base)

    def violations(self):
        """The compatibility violations of the head against the base."""
        return check_openapi.compatibility_violations(self.base, self.head)

    def api_8_2_unchanged_description_passes(self):
        """The same description as the base passes."""
        self.assertEqual(self.violations(), [])

    def api_8_2_removed_v1_path_fails(self):
        """A `/v1` path removed from the base fails."""
        del self.head["paths"]["/v1/things/{id}"]
        self.assertEqual(self.violations(), ["API-1.2: path /v1/things/{id} was removed"])

    def api_8_2_removed_operation_fails(self):
        """An operation removed from a `/v1` path fails."""
        self.head["paths"]["/v1/things"]["get"] = self.head["paths"]["/v1/things"].pop("post")
        self.assertEqual(self.violations(), ["API-1.2: operation post /v1/things was removed"])

    def api_8_2_removed_output_property_fails(self):
        """An output property removed from a response schema fails, also when nested."""
        del thing(self.head)["properties"]["name"]
        del thing(self.head)["properties"]["tags"]["items"]["properties"]["label"]
        self.assertEqual(
            self.violations(),
            [
                "API-1.2: post /v1/things response 200 application/json: "
                "output property name was removed",
                "API-1.2: post /v1/things response 200 application/json: "
                "output property tags.[].label was removed",
                "API-1.2: get /v1/things/{id} response 200 application/json: "
                "output property name was removed",
                "API-1.2: get /v1/things/{id} response 200 application/json: "
                "output property tags.[].label was removed",
            ],
        )

    def api_8_2_new_required_input_property_fails(self):
        """An input property that becomes required fails."""
        self.head["components"]["schemas"]["ThingInput"]["required"].append("colour")
        self.assertEqual(
            self.violations(),
            [
                "API-1.2: post /v1/things request body application/json: "
                "input property colour is newly required"
            ],
        )

    def api_8_2_new_required_parameter_fails(self):
        """A query parameter that becomes required fails."""
        self.head["paths"]["/v1/things/{id}"]["get"]["parameters"][1]["required"] = True
        self.assertEqual(
            self.violations(),
            ["API-1.2: get /v1/things/{id} query parameter detail is newly required"],
        )

    def api_8_2_changed_type_fails(self):
        """A changed `type` fails, in an output and in a parameter."""
        thing(self.head)["properties"]["id"]["type"] = "string"
        self.head["paths"]["/v1/things/{id}"]["get"]["parameters"][1]["schema"]["type"] = "string"
        self.assertEqual(
            self.violations(),
            [
                "API-1.2: post /v1/things response 200 application/json: "
                "type of id changed from integer to string",
                "API-1.2: get /v1/things/{id} query parameter detail: "
                "type changed from boolean to string",
                "API-1.2: get /v1/things/{id} response 200 application/json: "
                "type of id changed from integer to string",
            ],
        )

    def api_8_2_added_path_passes(self):
        """A path added under `/v1` passes."""
        self.head["paths"]["/v1/other"] = copy.deepcopy(self.head["paths"]["/healthz"])
        self.assertEqual(self.violations(), [])

    def api_1_2_an_operation_later_than_the_released_version_may_change(self):
        """`getThing`, since 0.4.0, may change its outputs and inputs while 0.3.0 is released."""
        del thing(self.head)["properties"]["name"]
        self.head["paths"]["/v1/things/{id}"]["get"]["parameters"][1]["required"] = True
        self.assertEqual(
            check_openapi.compatibility_violations(self.base, self.head, "0.3.0"),
            [
                "API-1.2: post /v1/things response 200 application/json: "
                "output property name was removed",
            ],
        )

    def api_1_2_an_operation_of_the_released_version_may_not_change(self):
        """Once 0.4.0 is released, `getThing`, since 0.4.0, breaks like any other operation."""
        self.head["paths"]["/v1/things/{id}"]["get"]["parameters"][1]["required"] = True
        expected = ["API-1.2: get /v1/things/{id} query parameter detail is newly required"]
        for released in ("0.4.0", "0.10.0", None):
            self.assertEqual(
                check_openapi.compatibility_violations(self.base, self.head, released),
                expected,
                released,
            )

    def api_1_2_an_unreleased_operation_cannot_be_removed_silently(self):
        """Only inputs and outputs may change: removing an unreleased operation still fails."""
        del self.head["paths"]["/v1/things/{id}"]
        self.assertEqual(
            check_openapi.compatibility_violations(self.base, self.head, "0.3.0"),
            ["API-1.2: path /v1/things/{id} was removed"],
        )

    def api_1_2_the_released_version_is_the_version_of_the_workspace(self):
        """The released version is `[workspace.package] version` of the base `Cargo.toml`."""
        text = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.5.0"\n'
        self.assertEqual(check_openapi.workspace_version(text), "0.5.0")
        with self.assertRaises(check_openapi.CheckError):
            check_openapi.workspace_version('[workspace.package]\nversion = "next"\n')

    def api_8_2_added_optional_input_property_passes(self):
        """An optional input property and an output property added pass."""
        self.head["components"]["schemas"]["ThingInput"]["properties"]["size"] = {"type": "integer"}
        thing(self.head)["properties"]["size"] = {"type": "integer"}
        self.assertEqual(self.violations(), [])


class RealDescriptionTests(unittest.TestCase):
    """The real route table against the real `openapi.yaml`."""

    @classmethod
    def setUpClass(cls):
        cls.routes = check_openapi.parse_routes(check_openapi.print_route_table())
        cls.description = check_openapi.load_description(
            REAL_DESCRIPTION.read_text(encoding="utf-8")
        )
        manifest = workspace.REPOSITORY_ROOT / "Cargo.toml"
        cls.version = check_openapi.workspace_version(manifest.read_text(encoding="utf-8"))

    def api_8_2_real_table_against_real_description_passes(self):
        """Every check passes on the real table and description, with themselves as the base."""
        self.assertEqual(
            check_openapi.violations(
                self.routes, self.description, self.description, REAL_DESCRIPTION, self.version
            ),
            [],
        )

    def tec_5_2_table_and_description_have_the_same_number_of_operations(self):
        """The route table and `openapi.yaml` have the same number of operations (TEC-5.2)."""
        self.assertEqual(len(self.routes), len(check_openapi.operations(self.description)))


if __name__ == "__main__":
    unittest.main()
