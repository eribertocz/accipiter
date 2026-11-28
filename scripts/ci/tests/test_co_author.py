"""Unit tests of the `co-author` check (FLU-5.4)."""
import unittest

import check_co_author

TRAILER = "Co-Authored-By: Claude Opus <noreply@anthropic.com>"


class CoAuthorTests(unittest.TestCase):
    """Case 4 of development-workflow.md."""

    def flu_5_4_commit_without_trailer_fails(self):
        """Case 4: a commit without the trailer fails."""
        commits = [
            ("a" * 40, f"feat(core): add a thing (#12)\n\n{TRAILER}\n"),
            ("b" * 40, "fix(core): fix the thing (#12)\n"),
        ]
        self.assertEqual(
            check_co_author.violations(commits),
            [f"FLU-5.4: commit {'b' * 12} has no 'Co-Authored-By: Claude' trailer"],
        )

    def flu_5_4_commit_with_trailer_passes(self):
        """The trailer passes among other trailers, whatever the case of its key."""
        message = "feat(core): add (#12)\n\nBody.\n\nSigned-off-by: A\nco-authored-by: Claude X\n"
        self.assertEqual(check_co_author.violations([("c" * 40, message)]), [])

    def flu_5_4_trailer_outside_last_paragraph_fails(self):
        """A trailer line in the body, not in the trailer block, does not count."""
        message = f"feat(core): add (#12)\n\n{TRAILER}\n\nMore text.\n"
        self.assertEqual(len(check_co_author.violations([("d" * 40, message)])), 1)

    def flu_5_4_other_co_author_fails(self):
        """A co-author that is not Claude does not count."""
        message = "feat(core): add (#12)\n\nCo-Authored-By: Someone <a@b.c>\n"
        self.assertEqual(len(check_co_author.violations([("e" * 40, message)])), 1)


if __name__ == "__main__":
    unittest.main()
