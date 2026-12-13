# Releasing

Releases are cut from `main` and published by the **Release** workflow
(`.github/workflows/release.yml`) when a `v<version>` tag is pushed. It builds and tests on
Windows, packages `disk-treemap-v<version>-windows-x64.zip` (the app, the preview DLL, the
install scripts, README and LICENSE) with a SHA-256 checksum, and publishes a GitHub release.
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

The workflow refuses a tag that doesn't match the version in `Cargo.toml`. To rebuild an
existing tag's release (say, after a workflow fix), run the workflow by hand from the Actions
tab with that tag. It replaces the release's files.
