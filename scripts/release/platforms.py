"""The platforms of a release (TEC-1.5) and how each one names its files (CIN-4.8).

The names are those of the delivery contract C6 1.1 of `ornis` (`DLV-2.2`, `DLV-3.2`).
"""
import dataclasses

# The oldest systems of C6 1.1 (`DLV-2.2`, `DLV-2.3`): macOS 14 and the GNU C library 2.34.
MACOS_MINIMUM = (14, 0)
GLIBC_NEWEST = (2, 34)


@dataclasses.dataclass(frozen=True)
class Platform:
    """One platform: its identifier in file names, its Rust target and its system."""

    identifier: str
    rust_target: str
    system: str

    @property
    def program_suffix(self):
        """`.exe` on Windows, nothing elsewhere."""
        return ".exe" if self.system == "windows" else ""

    @property
    def archive_suffix(self):
        """`.zip` on Windows, `.tar.gz` elsewhere."""
        return ".zip" if self.system == "windows" else ".tar.gz"


PLATFORMS = (
    Platform("linux-x86-64", "x86_64-unknown-linux-gnu", "linux"),
    Platform("macos-x86-64", "x86_64-apple-darwin", "macos"),
    Platform("macos-arm64", "aarch64-apple-darwin", "macos"),
    Platform("windows-x86-64", "x86_64-pc-windows-msvc", "windows"),
)
# The platform of the container image (CIN-4.7).
IMAGE_PLATFORM = PLATFORMS[0]


def platform(identifier):
    """Return the platform of an identifier; raise `ValueError` for any other text."""
    for candidate in PLATFORMS:
        if candidate.identifier == identifier:
            return candidate
    raise ValueError(f"CIN-4.8: unknown platform {identifier}")
