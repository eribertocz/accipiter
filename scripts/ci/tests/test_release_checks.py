"""Unit tests of the checks of a release: the libraries of the programs, the build commands and the
delivery check (CIN-4.3, CIN-4.8, CIN-4.9). Nothing is built or downloaded."""
import pathlib
import struct
import unittest

import build
import commands
import delivery_check
import libraries
import local_registry
import platforms

ELF = """
Dynamic Section:
  NEEDED               libm.so.6
  NEEDED               libc.so.6

Version References:
  required from libc.so.6:
    0x069691b4 0x00 04 GLIBC_2.34
    0x09691a75 0x00 02 GLIBC_2.2.5
"""
PE = "\tDLL Name: KERNEL32.dll\n\tDLL Name: api-ms-win-core-synch-l1-2-0.dll\n"
SIGNED = ["one.tar.gz", "two.zip"]


def mach_o(minimum, library):
    """Return an invented Mach-O header with its oldest system and one library."""
    name = library.encode() + b"\0"
    name += b"\0" * (-len(name) % 8)
    version = struct.pack("<6I", 0x32, 24, 1, minimum[0] << 16 | minimum[1] << 8, 0, 0)
    loaded = struct.pack("<6I", 0xC, 24 + len(name), 24, 0, 0, 0) + name
    return struct.pack("<8I", 0xFEEDFACF, 0, 0, 2, 2, len(version + loaded), 0, 0) + version + loaded


def report(*findings):
    """Return a report of `ornis-delivery` with findings `(code, file)`."""
    return {"findings": [{"code": code, "file": name} for code, name in findings]}


def missing(*names):
    """Return the findings of files without a signature."""
    return [(delivery_check.MISSING_SIGNATURE, f"{name}.sigstore.json") for name in names]


class LibraryTests(unittest.TestCase):
    """What the programs may need from the system."""

    def cin_4_8_linux_program_of_glibc_2_34_passes(self):
        """Symbols up to 2.34 and the libraries of the GNU C library."""
        self.assertEqual(libraries.linux_problems(ELF), [])

    def cin_4_8_newer_glibc_or_another_library_fails(self):
        """A newer symbol, or the C++ library, is named."""
        newer = ELF.replace("GLIBC_2.34", "GLIBC_2.38")
        self.assertEqual(libraries.linux_problems(newer), ["needs GLIBC_2.38"])
        other = ELF.replace("libm.so.6", "libstdc++.so.6")
        self.assertEqual(libraries.linux_problems(other), ["needs the library libstdc++.so.6"])

    def cin_4_8_program_that_was_not_read_fails(self):
        """An empty answer of `objdump` is never a pass."""
        self.assertTrue(libraries.linux_problems(""))
        self.assertTrue(libraries.windows_problems(""))

    def cin_4_8_windows_program_needs_no_visual_c_runtime(self):
        """Only libraries that Windows brings."""
        self.assertEqual(libraries.windows_problems(PE), [])
        runtime = PE + "\tDLL Name: VCRUNTIME140.dll\n"
        self.assertEqual(libraries.windows_problems(runtime),
                         ["needs the library vcruntime140.dll"])

    def cin_4_8_macos_program_runs_on_macos_14(self):
        """The oldest system it states is 14 or earlier, and its libraries are the system's."""
        system = "/usr/lib/libSystem.B.dylib"
        self.assertEqual(libraries.macos_problems(mach_o((14, 0), system)), [])
        self.assertEqual(libraries.macos_problems(mach_o((15, 0), system)), ["needs macOS 15.0"])
        self.assertEqual(libraries.macos_problems(mach_o((14, 0), "/opt/lib/x.dylib")),
                         ["needs the library /opt/lib/x.dylib"])


class BuildTests(unittest.TestCase):
    """How each platform is built."""

    def cin_4_3_every_platform_builds_with_the_lock_file(self):
        """`--locked`, both programs, and the paths of the machine remapped."""
        for platform in platforms.PLATFORMS:
            command = build.build_command(platform)
            self.assertIn("--locked", command)
            self.assertEqual(command.count("-p"), 2)
            flags = build.rust_flags(platform, pathlib.PurePosixPath("/here"), "/cargo-home")
            self.assertIn("--remap-path-prefix=/here=/accipiter", flags)

    def cin_4_3_only_windows_links_without_debug_information(self):
        """The linker obeys the last `/DEBUG`; without a PDB, two builds give the same programs."""
        for platform in platforms.PLATFORMS:
            flags = build.rust_flags(platform, pathlib.PurePosixPath("/here"), "/cargo-home")
            if platform.system == "windows":
                self.assertEqual(flags[-2:], ["-Clink-arg=/Brepro", "-Clink-arg=/DEBUG:NONE"])
            else:
                self.assertNotIn("/DEBUG", " ".join(flags))

    def cin_4_8_linux_builds_without_network_on_a_pinned_system(self):
        """The container is pinned by digest and cannot download anything."""
        command = build.in_container(["cargo"], {}, ["/here"], "/cargo-home/bin")
        self.assertIn("--network=none", command)
        self.assertRegex(build.LINUX_IMAGE, r"manylinux_2_28_x86_64@sha256:[0-9a-f]{64}$")


class DeliveryCheckTests(unittest.TestCase):
    """What the answer of `ornis-delivery` must be."""

    def cin_4_9_dry_run_passes_only_with_every_signature_missing(self):
        """Exactly the missing signatures, and the exit code of a check with findings."""
        found = report(*missing(*SIGNED))
        self.assertEqual(delivery_check.dry_run_problems(1, found, SIGNED), [])

    def cin_4_9_dry_run_fails_on_any_other_answer(self):
        """Another finding, a file that is not asked for a signature, or another exit code."""
        other = report(*missing(*SIGNED), ("ORN_DLV_CHECKSUM_MISMATCH", "one.tar.gz"))
        self.assertEqual(len(delivery_check.dry_run_problems(1, other, SIGNED)), 1)
        few = report(*missing("one.tar.gz"))
        self.assertEqual(len(delivery_check.dry_run_problems(1, few, SIGNED)), 1)
        self.assertTrue(delivery_check.dry_run_problems(0, report(), SIGNED))
        self.assertTrue(delivery_check.dry_run_problems(2, report(*missing(*SIGNED)), SIGNED))

    def cin_4_9_release_passes_only_without_findings(self):
        """A missing signature stops a release, and so does any other exit code."""
        self.assertEqual(delivery_check.release_problems(0, report()), [])
        self.assertTrue(delivery_check.release_problems(1, report(*missing("one.tar.gz"))))
        self.assertTrue(delivery_check.release_problems(2, report()))

    def cin_4_9_another_archive_of_ornis_is_refused(self):
        """The program runs only when its archive has the pinned SHA-256."""
        with self.assertRaisesRegex(commands.ReleaseError, "SHA-256"):
            delivery_check.install(pathlib.Path("/nonexistent"), lambda address: b"invented")


class LocalRegistryTests(unittest.TestCase):
    """The image goes to a registry of this machine as a release publishes it."""

    def setUp(self):
        """Record the calls of `skopeo` and the settings each one gets."""
        self.calls = []
        self.settings = []

    def skopeo(self, digest):
        """Return a fake `skopeo` whose registry gives a digest."""
        def run(arguments):
            self.settings.append(pathlib.Path(arguments[1]).read_text(encoding="utf-8"))
            self.calls.append(arguments[2:])
            return 0, f"{digest}\n", ""
        return run

    def cin_4_7_image_is_pushed_unchanged_and_named_by_its_digest(self):
        """`--preserve-digests`, and only that address without TLS."""
        address, digest = "127.0.0.1:5000", "sha256:" + "a" * 64
        name = local_registry.push("image.oci.tar", address, digest, self.skopeo(digest))
        self.assertEqual(name, f"{address}/accipiter@{digest}")
        self.assertEqual(self.calls[0][:3],
                         ["copy", "--preserve-digests", "oci-archive:image.oci.tar"])
        self.assertEqual(self.settings, [local_registry.plain_http(address)] * 2)

    def cin_4_7_another_digest_in_the_registry_is_refused(self):
        """The registry must give the digest of the release sheet."""
        with self.assertRaisesRegex(commands.ReleaseError, "CIN-4.7"):
            local_registry.push("image.oci.tar", "127.0.0.1:5000", "sha256:" + "a" * 64,
                                self.skopeo("sha256:" + "b" * 64))


if __name__ == "__main__":
    unittest.main()
