"""Unit tests of the `unsafe` check (ENG-3.1, TEC-1.3)."""
import pathlib
import tempfile
import unittest

import check_unsafe
import workspace
from fixtures import fixture

EXCEPTION_MANIFEST = """[package]
name = "accipiter-windows-acl"
version = "0.1.0"
edition = "2024"

[lints.rust]
unsafe_code = "deny"
"""
EXCEPTION_ROOT = """//! Invented root of the exception.
#![deny(unsafe_code)]

#[allow(unsafe_code, reason = "ENG-3.1: the one module that calls the system")]
mod system;
"""
EXCEPTION_MODULE = """//! Invented module that calls the system.

fn read() -> u32 {
    let value = 1;
    // SAFETY: invented reason, stated in one comment
    // that continues on a second line.
    unsafe { core::ptr::read(&value) }
}
"""
OTHER_MANIFEST = """[package]
name = "accipiter-contracts"
version = "0.1.0"
edition = "2024"
"""
OTHER_ROOT = """//! Invented crate. It mentions unsafe in a comment.
#![forbid(unsafe_code)]

const TEXT: &str = "unsafe";
"""


def violations(**changes):
    """Return the violations of an invented workspace: the exception and one other crate.

    Each keyword names a file (`manifest`, `root`, `module`, `other_root`) whose text replaces the
    valid one.
    """
    files = {
        "crates/accipiter-windows-acl/Cargo.toml": changes.get("manifest", EXCEPTION_MANIFEST),
        "crates/accipiter-windows-acl/src/lib.rs": changes.get("root", EXCEPTION_ROOT),
        "crates/accipiter-windows-acl/src/system.rs": changes.get("module", EXCEPTION_MODULE),
        "crates/accipiter-contracts/Cargo.toml": OTHER_MANIFEST,
        "crates/accipiter-contracts/src/lib.rs": changes.get("other_root", OTHER_ROOT),
    }
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        (root / "Cargo.toml").write_text(
            '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n', encoding="utf-8"
        )
        for relative, text in files.items():
            path = root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return check_unsafe.violations(root)


class UnsafeTests(unittest.TestCase):
    """Every crate root forbids unsafe code, except the one exception of ENG-3.1."""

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
        """Every crate root of this repository follows ENG-3.1."""
        self.assertEqual(check_unsafe.violations(workspace.REPOSITORY_ROOT), [])

    def eng_3_1_exception_passes(self):
        """The exception denies unsafe code, allows it in one module and comments each block."""
        self.assertEqual(violations(), [])

    def eng_3_1_allow_over_several_lines_passes(self):
        """The one `allow` may span several lines, as `rustfmt` writes a long reason."""
        root = EXCEPTION_ROOT.replace(
            '#[allow(unsafe_code, reason = "ENG-3.1: the one module that calls the system")]',
            '#[allow(\n    unsafe_code,\n    reason = "ENG-3.1: the one module that calls the system"\n)]',
        )
        self.assertEqual(violations(root=root), [])

    def eng_3_1_exception_root_without_deny_fails(self):
        """The root of the exception without `#![deny(unsafe_code)]` fails."""
        root = EXCEPTION_ROOT.replace("#![deny(unsafe_code)]\n", "")
        self.assertEqual(
            violations(root=root),
            ["ENG-3.1: crates/accipiter-windows-acl/src/lib.rs lacks #![deny(unsafe_code)]"],
        )

    def eng_3_1_exception_root_with_forbid_fails(self):
        """The exception cannot forbid unsafe code and allow it: `forbid` replaces `deny`."""
        root = EXCEPTION_ROOT.replace("deny(unsafe_code)", "forbid(unsafe_code)")
        self.assertEqual(
            violations(root=root),
            ["ENG-3.1: crates/accipiter-windows-acl/src/lib.rs lacks #![deny(unsafe_code)]"],
        )

    def eng_3_1_exception_lints_other_than_deny_fail(self):
        """The `[lints]` of the exception set `unsafe_code = "deny"`."""
        manifest = EXCEPTION_MANIFEST.replace('"deny"', '"allow"')
        self.assertEqual(
            violations(manifest=manifest),
            ['ENG-3.1: crates/accipiter-windows-acl/Cargo.toml lacks unsafe_code = "deny" '
             "in [lints.rust]"],
        )

    def eng_3_1_two_allowing_modules_fail(self):
        """Exactly one module allows unsafe code."""
        root = EXCEPTION_ROOT + (
            '\n#[allow(unsafe_code, reason = "a second module")]\nmod second;\n'
        )
        self.assertEqual(
            violations(root=root),
            ["ENG-3.1: accipiter-windows-acl allows unsafe code in 2 places; "
             "exactly one module may"],
        )

    def eng_3_1_no_allowing_module_fails(self):
        """The exception names its one allowing module."""
        root = EXCEPTION_ROOT.replace(
            '#[allow(unsafe_code, reason = "ENG-3.1: the one module that calls the system")]\n',
            "",
        )
        self.assertEqual(
            violations(root=root),
            ["ENG-3.1: accipiter-windows-acl allows unsafe code in 0 places; "
             "exactly one module may"],
        )

    def eng_3_1_allow_without_reason_fails(self):
        """The one `allow` states its reason."""
        root = EXCEPTION_ROOT.replace(
            ', reason = "ENG-3.1: the one module that calls the system"', ""
        )
        self.assertEqual(
            violations(root=root),
            ["ENG-3.1: crates/accipiter-windows-acl/src/lib.rs:4 allows unsafe code "
             "without a written reason"],
        )

    def eng_3_1_unsafe_block_without_safety_comment_fails(self):
        """Every `unsafe` block carries a `// SAFETY:` comment."""
        module = EXCEPTION_MODULE.replace("SAFETY: invented", "invented")
        self.assertEqual(
            violations(module=module),
            ["ENG-3.1: crates/accipiter-windows-acl/src/system.rs:7 has unsafe code "
             "without a // SAFETY: comment"],
        )

    def eng_3_1_safety_comment_separated_by_code_fails(self):
        """The comment sits right above the block, not above another line of code."""
        module = EXCEPTION_MODULE.replace(
            "    unsafe {", "    let other = 2;\n    unsafe {"
        )
        self.assertEqual(
            violations(module=module),
            ["ENG-3.1: crates/accipiter-windows-acl/src/system.rs:8 has unsafe code "
             "without a // SAFETY: comment"],
        )

    def eng_3_1_allow_in_another_crate_fails(self):
        """No other crate allows unsafe code, even under `forbid`."""
        other_root = OTHER_ROOT + "\n#[allow(unsafe_code)]\nmod hidden;\n"
        self.assertEqual(
            violations(other_root=other_root),
            ["ENG-3.1: crates/accipiter-contracts/src/lib.rs:6 allows unsafe code; "
             "only accipiter-windows-acl may"],
        )


if __name__ == "__main__":
    unittest.main()
