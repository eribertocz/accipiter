"""Unit tests of the check of the documentation examples (CIN-1.12)."""
import pathlib
import tempfile
import unittest

import check_doc_examples

WITH_EXAMPLE = """//! Invented crate.
//!
//! ```
//! assert_eq!(1 + 1, 2);
//! ```

#![forbid(unsafe_code)]
"""


def violations(library, binary_only=False):
    """Return the violations of an invented workspace of one library crate and one binary crate,
    whose library file holds `library`."""
    files = {
        "crates/accipiter-example/Cargo.toml": '[package]\nname = "accipiter-example"\n',
        "crates/accipiter-tool/Cargo.toml": '[package]\nname = "accipiter-tool"\n',
        "crates/accipiter-tool/src/main.rs": "//! Invented binary, with no example.\nfn main() {}\n",
    }
    if not binary_only:
        files["crates/accipiter-example/src/lib.rs"] = library
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        (root / "Cargo.toml").write_text(
            '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n', encoding="utf-8"
        )
        for relative, text in files.items():
            path = root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return check_doc_examples.violations(root)


MISSING = [
    "CIN-1.12: accipiter-example has no running example in the documentation of "
    "crates/accipiter-example/src/lib.rs"
]


class DocExampleTests(unittest.TestCase):
    """Every library crate holds a documentation example that runs."""

    def cin_1_12_a_library_with_an_example_passes(self):
        """A crate documentation with a plain or `rust` code block passes; a binary needs none."""
        self.assertEqual(violations(WITH_EXAMPLE), [])
        rust = WITH_EXAMPLE.replace("//! ```\n//! assert", "//! ```rust\n//! assert")
        self.assertEqual(violations(rust), [])
        self.assertEqual(violations("", binary_only=True), [])

    def cin_1_12_a_library_without_an_example_fails(self):
        """Row 19: a library crate whose `lib.rs` holds no example fails, naming the crate."""
        self.assertEqual(violations("//! Invented crate.\n\n#![forbid(unsafe_code)]\n"), MISSING)

    def cin_1_12_a_block_that_does_not_run_is_not_an_example(self):
        """A block marked `ignore`, `no_run`, `compile_fail` or `text`, a block of another
        language, and a block in an item's documentation are not examples of the crate."""
        for attributes in ("ignore", "no_run", "compile_fail", "text", "toml", "rust,ignore"):
            text = WITH_EXAMPLE.replace("//! ```\n//! assert", f"//! ```{attributes}\n//! assert")
            self.assertEqual(violations(text), MISSING, attributes)
        item = "//! Invented crate.\n\n/// ```\n/// assert!(true);\n/// ```\npub fn item() {}\n"
        self.assertEqual(violations(item), MISSING)

    def cin_1_12_the_closing_fence_of_a_text_block_does_not_open_an_example(self):
        """The fence that closes a block that does not run is not the start of an example."""
        text = "//! ```text\n//! a\n//! ```\n//!\n//! Prose.\n"
        self.assertEqual(violations(text), MISSING)


if __name__ == "__main__":
    unittest.main()
