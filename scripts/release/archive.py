"""The archives of a release (CIN-4.8 item 1), written the same way every time.

Entries are at the root and sorted by name; each has the time of the commit built, owner and
group 0, and the mode 0755 for a program and 0644 for any other file.
"""
import gzip
import io
import tarfile
import time
import zipfile

PROGRAM_MODE = 0o755
FILE_MODE = 0o644
DIRECTORY_MODE = 0o755
PRIVATE_MODE = 0o700
REGULAR_FILE = 0o100000
UNIX = 3


def tar_entry(name, mode, modified, size=0, owner=0):
    """Return a tar header without the names of the machine."""
    information = tarfile.TarInfo(name)
    information.mtime, information.mode, information.size = modified, mode, size
    information.uid = information.gid = owner
    return information


def compressed(content):
    """Return the gzip form of bytes, without a time or a name."""
    return gzip.compress(content, compresslevel=6, mtime=0)


def tar_gz(entries, modified):
    """Return the gzip-compressed tar of `(name, content, mode)` entries."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, content, mode in entries:
            archive.addfile(tar_entry(name, mode, modified, len(content)), io.BytesIO(content))
    return compressed(raw.getvalue())


def zip_bytes(entries, modified):
    """Return the zip of `(name, content, mode)` entries."""
    raw = io.BytesIO()
    with zipfile.ZipFile(raw, mode="w") as archive:
        for name, content, mode in entries:
            information = zipfile.ZipInfo(name, date_time=time.gmtime(modified)[:6])
            information.create_system = UNIX
            information.external_attr = (REGULAR_FILE | mode) << 16
            information.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(information, content)
    return raw.getvalue()


def archive(platform, programs, license_text, notices, modified):
    """Return the archive of a platform; `programs` maps each file name to its bytes."""
    entries = [(name, content, PROGRAM_MODE) for name, content in programs.items()]
    entries += [("LICENSE", license_text, FILE_MODE), ("NOTICES", notices, FILE_MODE)]
    entries.sort(key=lambda entry: entry[0].encode("utf-8"))
    write = zip_bytes if platform.archive_suffix == ".zip" else tar_gz
    return write(entries, modified)
