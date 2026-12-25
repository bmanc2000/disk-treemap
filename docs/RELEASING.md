# Releasing

Releases are cut from `main` and published by the **Release** workflow
(`.github/workflows/release.yml`) when a `v<version>` tag is pushed. It builds and tests on
Windows, packages `disk-treemap-v<version>-windows-x64.zip` (the app, the preview DLL, the
install scripts, README, LICENSE and third-party notices) with a SHA-256 checksum, and publishes a GitHub release.
Its notes are that version's section of `CHANGELOG.md`, followed by the merged pull requests.

## As changes land

Describe user-visible changes under **Unreleased** in `CHANGELOG.md`, in the pull request that
makes them.

## To release

Pick the version: while the major version is 0, bump the minor version for new features
(0.1.0 → 0.2.0) and the patch version for fixes only (0.2.0 → 0.2.1).

1. On an up-to-date, clean `main`:

   ```powershell
   .\scripts\release.ps1 0.2.0
   ```

   This creates `release/v0.2.0`, sets the version in `Cargo.toml`, dates the changelog, runs
   fmt, clippy and the tests, and opens a pull request.

2. When CI passes, merge that pull request. Then, on an up-to-date `main`:

   ```powershell
   .\scripts\release.ps1 0.2.0 -Tag
   ```

   This checks the version and changelog, then pushes the tag `v0.2.0`. Follow the workflow with
   `gh run watch`. The release appears on the Releases page when it finishes.

## What a release contains

- `disk-treemap-<version>-setup.exe`: the installer, made by Inno Setup from
  `installer/disk-treemap.iss`. It installs for the current user in
  `%LOCALAPPDATA%\Programs\DiskTreemap` without admin rights. It adds Start-menu and Apps &
  features entries and, optionally, the right-click "Open in Disk Treemap". It needs no
  PowerShell. `task installer` builds it locally (after
  `winget install JRSoftware.InnoSetup`, installing cargo-about as below, and `task wsl-server`
  for the WSL server it carries).
- `disk-treemap-v<version>-windows-x64.zip`: the portable app, with the PowerShell install scripts.

Both carry the WSL server, `wsl\x86_64\disk-treemap-server`, which the app installs into a distro
to scan it (see [design/wsl-server.md](design/wsl-server.md)). The workflow's `server` job builds
it on Ubuntu, statically linked (musl) so it runs on any x86_64 distro, and the Windows job takes
it from there. It isn't a release asset of its own. Only x86_64 is built: no ARM64.
- `SHA256SUMS.txt`: checksums of all of them.

## Third-party notices

The installer and the zip also carry `THIRD_PARTY_NOTICES.html`: the licenses of the crates, fonts,
Rust standard library and musl that are compiled into the app, the preview DLL and the WSL server.
[cargo-about](https://github.com/EmbarkStudios/cargo-about) writes it from `about.toml` and
`about.hbs`; CI and the Release workflow run `scripts/build-notices.ps1`. Locally:

```powershell
cargo install --locked --features cli cargo-about@0.9.3
task notices      # target\release\THIRD_PARTY_NOTICES.html
```

It fails when a dependency has a license that `about.toml` doesn't accept. Check that the license
allows shipping the app under MIT before adding it there. It also fails when a license file that
`about.toml` names has changed: look at the new file, then update its checksum.

## Code signing (optional)

Browsers and Windows SmartScreen warn about unsigned programs that few people have downloaded.
The cure is signing them. The Release workflow signs the app and the installer with Azure
Artifact Signing (formerly Trusted Signing, about US$10 a month) once these are set on the
repository:

- Variables: `SIGNING_ENDPOINT` (for example `https://eus.codesigning.azure.net/`),
  `SIGNING_ACCOUNT` (the signing account's name) and `SIGNING_PROFILE` (its certificate profile).
- Secrets: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `AZURE_CLIENT_SECRET`, for an app
  registration with the "Artifact Signing Certificate Profile Signer" role on the account.

Without them the files are published unsigned, and Windows asks "Windows protected your PC".
Choose **More info › Run anyway**.

## Notes

The workflow refuses a tag that doesn't match the version in `Cargo.toml`. To rebuild an
existing tag's release (say, after a workflow fix), run the workflow by hand from the Actions
tab with that tag. It replaces the release's files. This works for tags from after 2.0.1; the notices
need files that older tags don't have.
