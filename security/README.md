# Windows dependency advisory policy

Upgrade compatible vulnerable dependencies first. Do not disable audit warnings,
ignore whole crate families, or describe an accepted maintenance risk as fixed.

`node scripts/audit-rust-dependencies.mjs <output-directory>` runs pinned
`cargo-audit 0.22.2 --json --deny warnings` without any advisory, severity or target
filter. CI uploads that complete report even when evaluation fails. Cargo/tool,
JSON and unexpected output failures block the gate.

Only `x86_64-pc-windows-msvc` distribution is covered. The gate obtains the actual
normal/build dependency tree using locked Cargo resolution. It includes build
dependencies and unions features/parents across host and target contexts. Unlike
`cargo metadata`, this excludes inactive optional SQL drivers. Tests and other
platforms are not certified by this policy.

## Exception contract

Every entry in `rustsec-exceptions.json` names an exact advisory, package version,
finding kind, owner, evidence, follow-up and absolute UTC review deadline. Reviews
last at most 30 days. New/changed findings, newly reachable packages, changed
features or parents, expired reviews and unused exceptions fail CI. A maintainer
must review the evidence before changing an entry; updating a deadline is not a
dependency fix. Existing notices remain visible in the raw audit and decision log.

- RSA, GLib, obsolete macros and D-Bus entries must remain outside the Windows
  production tree. A future Linux release needs its own assessment.
- `rand 0.7.3` is a PHF build dependency. Its advisory requires the `log` feature,
  which is disabled; enabling it blocks the gate even if the graph is renewed.
- `fxhash`, `paste` and Unicode tables retain explicitly accepted, temporary
  maintenance risk through selectors, Specta and URLPattern. Follow up with the
  owning upstream; unrelated new vulnerabilities are not accepted.
- Production mod and catalog ZIP reading uses `compress-tools` (statically
  linked `libarchive`) paired with
  `modules/library/application/mods/archive/zip_metadata.rs` for flag-aware
  CP437/UTF-8 Central Directory names and pre-decompression quotas. `zip 9`
  remains in `[dependencies]` in `src-tauri/Cargo.toml` for preset diffing,
  cold-storage archive writing, and export packaging (`preset_diff.rs`,
  `cold_storage/archive.rs`, `export/mod.rs`) as well as test fixtures. Mod
  extraction rejects links, unsafe entry types, path traversal, and collisions,
  and uses bounded copying with no-overwrite creation. Catalog extraction
  accepts bounded metadata/avatar entries, not arbitrary archive destinations.
  The updater disables its legacy ZIP feature and retains signature-verified
  raw MSI/NSIS support. Do not re-enable ZIP updater assets.

Existing archive tests cover flag-aware CP437/UTF-8 filenames
(`staging_preserves_cp437_asset_names_that_also_form_valid_utf8`), traversal,
links, modes, collisions, passwords, compression, and resource limits.

For this temporary source-reachability justification, the exception binds the
entire Rust source tree (including build.rs) to a SHA-256 digest, normalized to LF
for Windows checkouts. This is deliberately conservative: _any_ Rust source
change requires a renewed reachability review, including new callers or aliases
that a text search for `.extract()` could miss. Do not automatically regenerate
the digest in CI. Remove these exceptions after a compatible upstream fix.

The 2026-10-20 DAL/DTO relocation was independently reviewed before renewing this
source digest. Archive readers, extraction entry points and updater features did
not change; the existing review deadline remains unchanged.

The subsequent Rust 1.99 lint compatibility change replaces three constant-size
chunk iterators with array chunks and one test-only literal formatting call.
Independent review confirmed the existing even-length guards and equivalent
iteration semantics; archive/updater reachability and review deadlines did not
change when renewing the source digest.

The 2026-12-13 audit remediation pass (`ARCH-02`, `ARCH-03`, `SEC-01`..`SEC-03`,
`BUG-01`..`BUG-03`, `PERF-01`..`PERF-02`) was reviewed before renewing the 30-day
window and source digest. Archive readers (`zip_reader.rs`), `tauri-plugin-updater`
features (`rustls-tls` only), and extraction entry points did not change.

The subsequent `zip 2.4.2` → `compress-tools` migration (`0014 #20`) routed mod
and catalog ZIP extraction through `compress-tools` + `zip_metadata.rs`
(preserving flag-aware CP437/UTF-8 parity), upgraded `zip` to `9` in
`[dependencies]` (used by `preset_diff.rs`, `cold_storage/archive.rs`, and
`export/mod.rs`), removed the 6 old `zip 2.4.2` exceptions, and renewed the
source digest.

The 2026-12-27 v3.0.1 release pass (Studio Brain V1-V6.5 with `parry3d`/`nalgebra`,
direct loader profiles, and collection/reconciliation hardening) was reviewed before
renewing the 30-day review window and Rust source tree digest. `zbus 5.14.0`
(`RUSTSEC-2026-0724`) remains outside the Windows dependency tree; `paste 1.0.15`
(`RUSTSEC-2024-0436`) added transitive `nalgebra`/`simba`/`gemm` parents; and
`heapless 0.8.0` (`RUSTSEC-2026-0574`..`RUSTSEC-2026-0582`) is only pulled by
`parry3d` -> `rstar 0.13.1` for `mesh_intersection.rs`, which EMMM never invokes
(and `rstar` only imports `heapless::binary_heap`, none of the affected types).

References: [RustSec ignores](https://github.com/rustsec/rustsec/blob/main/cargo-audit/README.md#ignoring-advisories),
[OpenVEX justifications](https://github.com/openvex/spec/blob/main/OPENVEX-SPEC.md#status-labels),
[ZIP advisory](https://rustsec.org/advisories/RUSTSEC-2026-0368.html).

## Pre-release AV verification

Before publishing a draft GitHub Release:

- Upload the draft `.msi` installer to VirusTotal to check for heuristic false positives.
- If Microsoft Defender flags the `.msi`, submit it via [Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) (_Software developer_ -> _Incorrectly detected as malware_) before publishing.
- Confirm `SHA256SUMS.txt` is attached to the release and matches the uploaded `.msi`.
