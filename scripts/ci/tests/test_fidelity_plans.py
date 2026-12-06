"""Unit tests of the compilation of the fidelity plans (EXD-8.1), on an invented case."""
import contextlib
import io
import os
import pathlib
import tempfile
import unittest
from unittest import mock

import fidelity_plans


class FidelityPlansTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.model = self.root / "models" / "invented"
        (self.model / "contexts").mkdir(parents=True)

    def tearDown(self):
        self.temporary.cleanup()

    def case(self, **extra):
        return {
            "id": "invented-001",
            "model": "invented",
            "security_context": "analyst.json",
            "query": {"contract": "menura.query"},
            "expect": {"outcome": "plan", "rows": "invented-001.csv"},
            **extra,
        }

    def exd_8_1_the_query_is_compiled_with_the_files_of_its_model(self):
        arguments = fidelity_plans.compile_arguments(
            pathlib.Path("menura"), self.model, self.case(), self.root
        )
        self.assertEqual(arguments[:2], ["menura", "compile"])
        self.assertIn(str(self.model / "contexts" / "analyst.json"), arguments)
        self.assertNotIn("--catalog-state", arguments)
        self.assertNotIn("--load-options", arguments)
        self.assertEqual((self.root / "query.json").read_text(), '{"contract": "menura.query"}')

    def exd_8_1_load_options_compile_options_and_state_are_passed_when_present(self):
        (self.model / "catalog-state.json").write_text("{}")
        case = self.case(load_options={"model_name": "shop"}, compile_options={"actor": "a"})
        arguments = fidelity_plans.compile_arguments(pathlib.Path("menura"), self.model, case, self.root)
        for option in ("--catalog-state", "--load-options", "--compile-options"):
            self.assertIn(option, arguments)
        self.assertEqual((self.root / "load_options.json").read_text(), '{"model_name": "shop"}')

    def exd_8_1_without_the_data_it_skips_or_fails_in_ci(self):
        output = io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=True), contextlib.redirect_stdout(output):
            self.assertEqual(fidelity_plans.skip_or_fail("no data"), 0)
        self.assertEqual(output.getvalue(), "skip fidelity-plans (no data)\n")
        with mock.patch.dict(os.environ, {"CI": "true"}), contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(fidelity_plans.skip_or_fail("no data"), 1)
