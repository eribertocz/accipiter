"""Unit tests of the `unsafe` check (ENG-3.1, TEC-1.3)."""
import unittest

import check_unsafe
import workspace
from fixtures import fixture


class UnsafeTests(unittest.TestCase):
    """Every crate root forbids unsafe code."""

    def eng_3_1_root_without_forbid_fails(self):
        """A crate root without `#![forbid(unsafe_code)]` fails."""
        self.assertEqual(
            check_unsafe.violations(fixture("unsafe", "missing-forbid")),
            ["ENG-3.1: crates/accipiter-worker/src/main.rs lacks #![forbid(unsafe_code)]"],
        )

    def eng_3_1_root_with_forbid_passes(self):
        """A binary root with the attribute passes."""
        self.assertEqual(check_unsafe.violations(fixture("unsafe", "forbidden")), [])

    def eng_3_1_real_workspace_passes(self):
        """Every crate root of this repository forbids unsafe code."""
        self.assertEqual(check_unsafe.violations(workspace.REPOSITORY_ROOT), [])


if __name__ == "__main__":
    unittest.main()
