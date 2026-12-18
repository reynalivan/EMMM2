# Code Signing Policy

> **Status:** Application pending review by the SignPath Foundation. Current Windows `.msi` releases are **unsigned** until onboarding is approved and integrated into CI.

Once approved, this project will use free code signing provided by [SignPath.io](https://about.signpath.io/), with a certificate issued by the [SignPath Foundation](https://signpath.org/).

## Project Information

- **Project:** EMMM — 3DMigoto Mod Manager
- **Repository:** <https://github.com/reynalivan/EMMM2>
- **License:** [GPL-3.0-only](LICENSE)
- **Scope:** Local folder and INI manager for 3DMigoto mod libraries on Windows (GIMI, SRMI, ZZMI, WWMI, EFMI). EMMM does not inject DLLs or modify game process memory.

## Team Roles

Members are granted access only to the roles required for their responsibilities:

- **Committers and Reviewers:** [reynalivan](https://github.com/reynalivan) (`reynal.ivando@gmail.com`)
- **Approvers:** [reynalivan](https://github.com/reynalivan) (`reynal.ivando@gmail.com`)

External pull requests require maintainer review before being merged into `main`.

## Build and Release Provenance

- Signed Windows release artifacts (`.msi` installers) are built **exclusively** on clean, hosted GitHub Actions runners via [`.github/workflows/release.yml`](.github/workflows/release.yml) from version tags matching `vMAJOR.MINOR.PATCH`.
- Locally built binaries are never submitted for signing.
- Releases run the locked Rust dependency audit gate (`scripts/audit-rust-dependencies.mjs` with `cargo-audit`), produce `SHA256SUMS.txt`, and are published as GitHub draft releases (`releaseDraft: true`) for manual verification prior to public release.
- Updater metadata (`latest.json`) is additionally signed with minisign (`TAURI_SIGNING_PRIVATE_KEY`).

## Privacy and Security

- **Privacy Policy:** See [PRIVACY.md](PRIVACY.md) for details on opt-in diagnostics and user-initiated network connections.
- **Dependency & AV Security Policy:** See [security/README.md](security/README.md).
- **Reporting issues:** Open an issue at <https://github.com/reynalivan/EMMM2/issues> or contact `reynal.ivando@gmail.com`.
