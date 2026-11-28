"""Unit tests of the `language` check (FLU-10)."""
import io
import unittest
from unittest import mock

import check_language


class LanguageTests(unittest.TestCase):
    """The check warns about text that is not English and never fails."""

    def flu_10_1_spanish_title_warns_and_passes(self):
        """A Spanish title gives a warning, and the check exits 0."""
        event = {"pull_request": {"title": "Agregar la validación del token", "body": ""}}
        output = io.StringIO()
        with mock.patch("sys.stdout", output):
            code = check_language.report(event, [])
        self.assertEqual(code, 0)
        self.assertEqual(
            output.getvalue(),
            "::warning::FLU-10.1: the title looks Spanish: 'ó', 'agregar'\n",
        )

    def flu_10_1_spanish_punctuation_and_words(self):
        """Spanish punctuation, letters and common words are found in any text."""
        texts = [("commit 1234567", "¿Funciona? ¡Sí! Pero falta una prueba")]
        self.assertEqual(
            check_language.findings(texts),
            ["FLU-10.1: commit 1234567 looks Spanish: '¿', '¡', 'í', 'pero', 'una', 'prueba'"],
        )

    def flu_10_1_english_text_gives_no_warning(self):
        """English text, including words that contain a Spanish word, gives nothing."""
        texts = [("the description", "Separate the queue and the unattended test.")]
        self.assertEqual(check_language.findings(texts), [])

    def flu_10_2_every_text_is_checked(self):
        """Title, description and each commit message are checked."""
        event = {"pull_request": {"title": "ok", "body": "Gracias"}}
        commits = [("f" * 40, "feat: archivo nuevo")]
        self.assertEqual(
            check_language.findings(check_language.texts_of(event, commits)),
            [
                "FLU-10.1: the description looks Spanish: 'gracias'",
                f"FLU-10.1: commit {'f' * 12} looks Spanish: 'archivo', 'nuevo'",
            ],
        )

    def flu_10_2_internal_error_warns_and_passes(self):
        """An error while reading the inputs is a warning, never a failure."""
        output = io.StringIO()
        with mock.patch("sys.stdout", output), mock.patch.dict("os.environ", {}, clear=True):
            code = check_language.main()
        self.assertEqual(code, 0)
        self.assertTrue(output.getvalue().startswith("::warning::FLU-10: the check could not run"))


if __name__ == "__main__":
    unittest.main()
