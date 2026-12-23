"""Check what the programs of a platform need from the system (CIN-4.8).

- Linux: no symbol of the GNU C library newer than 2.34, and no library outside it;
- macOS: they run on macOS 14 and need only libraries of the system;
- Windows: they need only libraries that Windows brings, so not the Visual C++ runtime.

ELF and PE programs are read with `objdump -p`, Mach-O programs here, so every platform is
checked on the Linux machine that assembles the release.
"""
import re
import struct

import platforms
from commands import ReleaseError, output_of

GLIBC_LIBRARIES = {
    "libc.so.6", "libm.so.6", "libdl.so.2", "libpthread.so.0", "librt.so.1", "libutil.so.1",
    "libresolv.so.2", "ld-linux-x86-64.so.2",
}
WINDOWS_LIBRARIES = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "crypt32.dll", "kernel32.dll",
    "ntdll.dll", "ole32.dll", "rstrtmgr.dll", "secur32.dll", "shell32.dll", "user32.dll",
    "userenv.dll", "ws2_32.dll",
}
WINDOWS_CORE = "api-ms-win-core-"
MACOS_LIBRARIES = ("/usr/lib/", "/System/Library/")
NEEDED = re.compile(r"^\s*NEEDED\s+(\S+)", re.MULTILINE)
GLIBC_SYMBOL = re.compile(r"\bGLIBC_(\d+)\.(\d+)")
IMPORTED = re.compile(r"^\s*DLL Name:\s*(\S+)", re.MULTILINE)
MACH_O_64 = 0xFEEDFACF
MACH_O_HEADER = 32
BUILD_VERSION = 0x32
LOADED_LIBRARIES = {0xC, 0x18 | 0x80000000, 0x1F | 0x80000000}


def linux_problems(headers):
    """Return the problems of an ELF program, from the text of `objdump -p`."""
    libraries = set(NEEDED.findall(headers))
    versions = {(int(major), int(minor)) for major, minor in GLIBC_SYMBOL.findall(headers)}
    if not libraries:
        return ["names no library: it was not read"]
    found = [f"needs the library {name}" for name in sorted(libraries - GLIBC_LIBRARIES)]
    return found + [f"needs GLIBC_{major}.{minor}" for major, minor in sorted(versions)
                    if (major, minor) > platforms.GLIBC_NEWEST]


def windows_problems(headers):
    """Return the problems of a PE program, from the text of `objdump -p`."""
    libraries = {name.lower() for name in IMPORTED.findall(headers)}
    if not libraries:
        return ["names no library: it was not read"]
    return [f"needs the library {name}" for name in sorted(libraries - WINDOWS_LIBRARIES)
            if not name.startswith(WINDOWS_CORE)]


def load_commands(program):
    """Yield the kind and the bytes of every load command of a 64-bit Mach-O program."""
    magic, _, _, _, count = struct.unpack_from("<5I", program)
    if magic != MACH_O_64:
        raise ReleaseError("CIN-4.8: a macOS program is not a 64-bit Mach-O file")
    offset = MACH_O_HEADER
    for _ in range(count):
        kind, size = struct.unpack_from("<2I", program, offset)
        yield kind, program[offset:offset + size]
        offset += size


def macos_problems(program):
    """Return the problems of a Mach-O program."""
    minimum, found = None, []
    for kind, content in load_commands(program):
        if kind == BUILD_VERSION:
            version = struct.unpack_from("<I", content, 12)[0]
            minimum = (version >> 16, version >> 8 & 0xFF)
        elif kind in LOADED_LIBRARIES:
            start = struct.unpack_from("<I", content, 8)[0]
            name = content[start:].split(b"\0", 1)[0].decode("utf-8")
            if not name.startswith(MACOS_LIBRARIES):
                found.append(f"needs the library {name}")
    if minimum is None:
        found.append("states no oldest macOS version")
    elif minimum > platforms.MACOS_MINIMUM:
        found.append(f"needs macOS {minimum[0]}.{minimum[1]}")
    return found


def check(platform, paths):
    """Raise `ReleaseError` with every problem of the programs of the platform."""
    found = []
    for path in paths:
        if platform.system == "macos":
            problems = macos_problems(path.read_bytes())
        else:
            read = linux_problems if platform.system == "linux" else windows_problems
            problems = read(output_of(["objdump", "-p", path]))
        found += [f"CIN-4.8: {platform.identifier} {path.name} {problem}" for problem in problems]
    if found:
        raise ReleaseError("\n".join(found))
