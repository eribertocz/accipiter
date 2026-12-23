"""Unit tests of the downloads that are tried again (CIN-3.3): nothing is downloaded."""
import contextlib
import io
import subprocess
import unittest
import urllib.error
from unittest import mock

import attempts
import fetch_previous_release
import github_api
import image
import pull_image


def http_error(code):
    """Return the error of an address that answers `code`."""
    return urllib.error.HTTPError("https://a.test.example", code, "invented", {}, None)


class AttemptsTests(unittest.TestCase):
    """A download is tried at most three times, and only when the network failed."""

    def setUp(self):
        self.pauses = []
        waiting = mock.patch("attempts.time.sleep", self.pauses.append)
        waiting.start()
        self.addCleanup(waiting.stop)

    def cin_3_3_a_download_that_fails_once_is_tried_again(self):
        download = mock.Mock(side_effect=[urllib.error.URLError("no network"), b"content"])
        self.assertEqual(attempts.attempt(download), b"content")
        self.assertEqual(len(self.pauses), 1)

    def cin_3_3_a_download_that_always_fails_stops_after_three_tries(self):
        download = mock.Mock(side_effect=http_error(503))
        with self.assertRaises(urllib.error.HTTPError):
            attempts.attempt(download)
        self.assertEqual(download.call_count, 3)
        self.assertLess(self.pauses[0], self.pauses[1])

    def cin_3_3_an_answer_that_no_try_changes_is_not_asked_again(self):
        for error in (http_error(404), http_error(403), ValueError("not JSON")):
            download = mock.Mock(side_effect=error)
            with self.assertRaises(type(error)):
                attempts.attempt(download)
            self.assertEqual(download.call_count, 1, error)

    def cin_3_3_every_http_download_is_tried_again(self):
        downloads = {
            "fetch_previous_release": lambda: fetch_previous_release.download("SHA256SUMS"),
            "github_api": lambda: github_api.fetch_json("issues/1"),
            "image": lambda: image.fetch("https://a.test.example"),
        }
        for name, download in downloads.items():
            answers = [urllib.error.URLError("no network"), io.BytesIO(b"{}")]
            with mock.patch("urllib.request.urlopen", side_effect=answers) as opened:
                self.assertIn(download(), (b"{}", {}), name)
            self.assertEqual(opened.call_count, 2, name)

    def cin_3_3_an_image_that_cannot_be_pulled_says_why(self):
        failed = subprocess.CompletedProcess([], 1, "no route to host\n")
        output = io.StringIO()
        with mock.patch("subprocess.run", return_value=failed):
            with self.assertRaisesRegex(pull_image.PullError, "no route to host"):
                pull_image.pull("a.test.example/image", run=subprocess.run)
        self.assertEqual(len(self.pauses), 2)
        with mock.patch.object(pull_image, "pull", side_effect=pull_image.PullError("why")):
            with contextlib.redirect_stdout(output):
                self.assertEqual(pull_image.main(["a.test.example/image"]), 1)
        self.assertEqual(output.getvalue(), "FAIL pull-image\nwhy\n")

    def cin_3_3_an_image_pulled_at_the_second_try_passes(self):
        run = mock.Mock(side_effect=[
            subprocess.CompletedProcess([], 1, "timeout\n"),
            subprocess.CompletedProcess([], 0, "sha256:0\n"),
        ])
        pull_image.pull("a.test.example/image", run=run)
        self.assertEqual(run.call_count, 2)


if __name__ == "__main__":
    unittest.main()
