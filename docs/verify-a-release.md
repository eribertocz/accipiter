# Verify a release

Every release of Accipiter is built by the release workflow (`.github/workflows/release.yml`)
from the tag the maintainer created on `main`. Each binary and each bill of materials carries a
signed provenance attestation, and the release lists the SHA-256 sum of every binary in
`SHA256SUMS` (CIN-4.3, CIN-4.5). Check both before you install a binary.

The examples use version `0.1.0` on Linux x86-64. Replace the version and the platform
(`linux-x86-64`, `macos-x86-64`, `macos-arm64` or `windows-x86-64`) with yours.

## 1. Download the binary and the sums

From the page of the release, download the binary, `SHA256SUMS` and, if you want to check it
too, the bill of materials (`accipiter-0.1.0-linux-x86-64.cdx.json`, CycloneDX 1.5 JSON).

With the GitHub command-line tool:

```sh
gh release download v0.1.0 --repo eribertocz/accipiter \
  --pattern 'accipiter-0.1.0-linux-x86-64' --pattern 'SHA256SUMS'
```

## 2. Check the SHA-256 sum

The sum of the file you downloaded must equal the line of `SHA256SUMS` with its name.

```sh
sha256sum --check --ignore-missing SHA256SUMS      # Linux
shasum -a 256 --check --ignore-missing SHA256SUMS  # macOS
```

The command prints `OK` after the name of the binary. Any other answer means the file is not the
one the release published: do not install it.

On Windows, in PowerShell, compare the output of the following command with the line of
`SHA256SUMS` (the comparison ignores case):

```powershell
Get-FileHash -Algorithm SHA256 accipiter-0.1.0-windows-x86-64.exe
```

## 3. Check the provenance

The provenance attestation proves that the file was built by the release workflow of this
repository, from the commit of the tag. Verify it with GitHub's command-line tool:

```sh
gh attestation verify accipiter-0.1.0-linux-x86-64 \
  --repo eribertocz/accipiter \
  --signer-workflow eribertocz/accipiter/.github/workflows/release.yml \
  --source-ref refs/tags/v0.1.0
```

The command succeeds and prints the verified attestation. Any failure means the provenance of
the file cannot be shown: do not install it. The same command verifies a bill of materials.

## What a release holds

- `accipiter-<version>-<platform>` and `accipiter-worker-<version>-<platform>` (`.exe` on
  Windows), for the four platforms;
- `SHA256SUMS`, the sums of those binaries;
- `<binary>-<version>-<platform>.cdx.json`, the bill of materials of each binary;
- every JSON Schema of the `accipiter.*` contracts (API-8.3) and `openapi.yaml`;
- `traceability.md`, each rule of the version with the tests and cases that cover it (TST-1.4);
- from 0.3.0, `compatibility-matrix.json` and `compatibility-matrix.md`, the combinations the
  release was verified with (CIN-5). A combination the matrix does not list is unverified.

## How to release

For the maintainer. From the web interface of the repository, create a release: a new tag
`vX.Y.Z` on `main`, matching the version of `Cargo.toml`, and the release notes, with every
contract change (CIN-4.1, CIN-4.2). The release workflow then checks the tag and attaches every
asset to that release, keeping its title and notes and adding one last line that links this
guide. If any step fails, the release stays without artifacts: correct it with a new patch
version (CIN-4.4).
