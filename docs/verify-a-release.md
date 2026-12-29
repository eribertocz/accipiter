# Verify a release

Every release of Accipiter is built by the release workflow (`.github/workflows/release.yml`)
from the tag the maintainer created on `main`. From 0.6.0 a release is a delivery under the
contract C6 1.1 of [`ornis`](https://github.com/eribertocz/ornis) (CIN-4.8): one archive per
platform, a container image, a bill of materials per archive, a release sheet and a checksums
file, each with a signature of its own. Check a file before you install it, in one of these ways
(CIN-4.5):

1. [with `ornis-delivery check`](#1-with-ornis-delivery), which checks the whole release;
2. [with its Sigstore bundle](#2-with-its-sigstore-bundle), which proves where the file was built;
3. [with its SHA-256 sum](#3-with-its-sha-256-sum), which only shows that the download is whole.

The examples use version `0.10.0` on Linux x86-64. Replace the version and the platform
(`linux-x86-64`, `macos-x86-64`, `macos-arm64` or `windows-x86-64`) with yours. A release before
0.6.0 has other files: the guide at its own tag explains them.

## 1. With `ornis-delivery`

`ornis-delivery` is a program of the [releases of `ornis`](https://github.com/eribertocz/ornis/releases),
0.2.2 or later. It needs every file of the release, in one directory:

```sh
gh release download v0.10.0 --repo eribertocz/accipiter --dir accipiter-0.10.0
ornis-delivery check accipiter-0.10.0
```

It exits 0 when every file is there, matches the release sheet and the checksums file, and has a
valid signature. With any finding it exits with another status and names the file: do not install
the release. The release workflow runs the same check before it publishes anything (CIN-4.9).

## 2. With its Sigstore bundle

`<file>.sigstore.json` holds the signature and the provenance of `<file>`, and of no other file
(CIN-4.8). It proves that the file was built by the release workflow of this repository, from the
commit of the tag. Download both and verify them with GitHub's command-line tool:

```sh
gh release download v0.10.0 --repo eribertocz/accipiter \
  --pattern 'accipiter-0.10.0-linux-x86-64.tar.gz*'
gh attestation verify accipiter-0.10.0-linux-x86-64.tar.gz \
  --bundle accipiter-0.10.0-linux-x86-64.tar.gz.sigstore.json \
  --repo eribertocz/accipiter \
  --signer-workflow eribertocz/accipiter/.github/workflows/release.yml \
  --source-ref refs/tags/v0.10.0
```

The command succeeds and prints the verified attestation. Any failure means the provenance of
the file cannot be shown: do not install it.

## 3. With its SHA-256 sum

`accipiter-0.10.0-sha256sums.txt` lists the sum of every file of the release except the bundles and
itself. A sum is worth what its source is: verify this file with its own bundle first, as above.

```sh
sha256sum --check --ignore-missing accipiter-0.10.0-sha256sums.txt      # Linux
shasum -a 256 --check --ignore-missing accipiter-0.10.0-sha256sums.txt  # macOS
```

The command prints `OK` after the name of each file you downloaded. Any other answer means the
file is not the one the release published: do not install it.

On Windows, in PowerShell, compare the output of the following command with the line of the
checksums file (the comparison ignores case):

```powershell
Get-FileHash -Algorithm SHA256 accipiter-0.10.0-windows-x86-64.zip
```

## The container image

The image is a file of the release, `accipiter-0.10.0-linux-x86-64.oci.tar`, and is also in the
registry as `ghcr.io/eribertocz/accipiter:0.10.0`, with the same digest (CIN-4.7). The release sheet
states that digest. Verify the sheet as above, then take the image by its digest, which always
names the same image, as a tag may not:

```sh
digest="$(jq -r '.files[] | select(.role == "image") | .image_digest' accipiter-0.10.0-release.json)"
docker pull "ghcr.io/eribertocz/accipiter@${digest}"
```

## What a release holds

- `accipiter-<version>-<platform>.tar.gz` (`.zip` on Windows), for the four platforms: `accipiter`
  and `accipiter-worker` (`.exe` on Windows), `LICENSE`, and `NOTICES`, the license texts of every
  third-party component of the programs;
- `accipiter-<version>-<platform>.cdx.json`, the bill of materials of each archive (CycloneDX 1.5);
- `accipiter-<version>-linux-x86-64.oci.tar`, the container image, an OCI image layout;
- `accipiter-<version>-release.json`, the release sheet: the version, its commit, its files and how
  to run them;
- `accipiter-<version>-sha256sums.txt`, the SHA-256 sums;
- `<file>.sigstore.json`, the signature of each of the files above;
- every JSON Schema of the `accipiter.*` contracts (API-8.3) and `openapi.yaml`;
- `traceability.md`, each rule of the version with the tests and cases that cover it (TST-1.4);
- `compatibility-matrix.json` and `compatibility-matrix.md`, the combinations the release was
  verified with (CIN-5). A combination the matrix does not list is unverified.

The same commit gives the same files, byte for byte, the bundles excepted (CIN-4.8).

## How to release

For the maintainer. From the web interface of the repository, create a release: a new tag
`vX.Y.Z` on `main`, matching the version of `Cargo.toml`, and the release notes, with every
contract change (CIN-4.1, CIN-4.2). Before that, the workflow `delivery` must be green on that
commit (CIN-4.2, CIN-4.9). The release workflow then checks the tag; builds, signs and checks the
files; attaches them to that release, keeping its title and notes and adding one last line that
links this guide; and pushes the image. If any step fails, the release stays without artifacts:
correct it with a new patch version (CIN-4.4).
