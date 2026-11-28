"""Paths of the invented fixture workspaces used by the unit tests."""
import pathlib

FIXTURES = pathlib.Path(__file__).resolve().parent / "fixtures"


def fixture(*parts):
    """Return the path of one fixture workspace."""
    return FIXTURES.joinpath(*parts)
