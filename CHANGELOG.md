# Changelog

All notable changes to EMMM are documented in this file.

## 3.0.0 — 2026-12-25

Major release expanding EMMM into a full local 3DMigoto Mods Studio with an integrated AI MCP server, live WebGPU 3D editing, built-in GameBanana Discover & Browser, Cold Storage, full Action History undo/redo, 5-language parity, and hardened Windows security.

### Local AI Assistant Bridge (MCP)

- Added built-in stdio MCP server via `emmm.exe --mcp-stdio` (Opsi A, no `externalBin` sidecar required) plus standalone `emmm-mcp` binary and `--mcp-self-check` diagnostics.
- Exposed **159 tools** (**68 read-only** + **91 guarded mutations**: 84 workspace + 7 INI cleanup), 7 resources, and 6 prompts covering games, mods, objects CRUD, collections editing, conflict/health diagnostics, INI editing/merging/repair, keybindings, overlay/KeyViewer, 3D snapshots, thumbnails/crop/gallery, bulk toggle, mod inbox, import batches, downloads, Discover/GameBanana links, Cold Storage, duplicates, ShaderFixes, bisect sessions, modpack export, themes (including JSON import), settings, daily snapshots, reverts/rollbacks, reconcile, and maintenance.
- Enforced strict security & safety guardrails: read-only SQLite access outside the live bridge, Windows user-only Named Pipe ACLs (`D:P(A;;GA;;;{sid})`), session bearer token with constant-time comparison and stale PID rejection, canonical path containment for folders/files/INIs, `dry_run` preview mode, `confirm=true` requirement on high-impact/destructive operations, `destructiveHint` MCP annotations, cross-process file-locked `mcp-audit.jsonl`, concurrent JSON-RPC dispatch (`JoinSet`), and release-mode `--mcp-self-check` console attachment.
- Added **Settings → Extensions → AI Assistant Bridge (MCP)** with live status indicator, Claude Desktop / Cursor / Antigravity / Codex config presets (JSON & TOML), copyable setup guide, Workspace & INI mutation toggles, custom executable/workspace paths, restart/re-copy reminder banner, exposed tool catalog, and recent AI activity viewer.

### Mods Studio & Live 3D Preview

- Added **Mods Studio** combining **Looks**, **Skin**, **Wet & Cloth**, **Recolor** (multi-layer), **Body Shape**, **Parts & Keys**, and **Fix & Tools** (Mod Doctor) in one unified single-open accordion workflow with Undo/Redo, Snapshot A/B, live 3D preview sync, and Space original peek.
- Added **Glossy Skin** & **Skin Tan** editing for GIMI, SRMI, ZZMI, and HIMI with levels, pores/finish presets, multi-tone & black-edge suppression, smart mask v2 preview, tan-only mode, automatic Face sidecar sync, bulk status badges, and one-click revert backups.
- Added **Body Shape** mesh deformation (chest, waist, hips, thighs) with bone analyzer, presets, live 3D preview, and backup revert.
- Added **Texture Tools** batch optimizer (4K/8K downscaling to 2K with BC7/DX10 handling, cancel support, and full backup restore).
- Added **3D Lighting Studio** (WebGPU) with live VB/IB loader, TSL lightmap/normalmap shading, Studio/Outdoor/Sunset/Night presets, camera angles, turntable spin, interactive toggle variants, submesh visibility, 3D Inspect click-to-edit routing, Mixamo animation support, and self-reliant **3D Face & Part Autofill** (auto-find from F8 FrameAnalysis dump, manual folder pick, or optional base-asset download).
- Added **Mod Merger** (merge multiple mods into a cycled mod with rollback) and **Auto-Variant** rule builder with preview and removal.
- Added thumbnail crop & batch crop inspection queue, 3D snapshot capture/cache, custom gallery image import/hide/remove, and Blender open/detect helpers.

### Discover, Built-in Browser & Smart Import

- Added **GameBanana Discover** catalog browser with rich filtering, file-contents tree inspection, linked-mod badges, **Update Checker** with "Update All", backup/restore on update, and link/unlink local mod controls.
- Added **Built-in Browser** (isolated local WebView2 profile) with tabs, bookmarks, EasyList/EasyPrivacy adblock filters, download queue with speed/pause/cancel/retry/limit controls, missing-file detection, and download security/disk-space guardrails.
- Upgraded **Mod Inbox** & **Smart Import** wizard with drag-and-drop folders/ZIP/7z/RAR (including password-protected archives), nested pack unpacking, deep matching/hash learning, duplicate detection, readiness preview, and safer post-import review.
- Added **Top Bar Task Center** popover unifying active downloads, background indexing progress, tasks, and available app updates.

### Automation, KeyViewer & In-Game Overlay

- Added **KeyViewer `card_image` pure-Rust renderer** (Unicode/CJK/Korean, raised 3D-style keycaps, role indicators, rounded cards, cached DDS/PNG generation, and Settings preview).
- Upgraded **In-Game Overlay** with layout modes, monitor/DPI work-area clamping, gamepad navigation & combo bindings, pinned mode, and keyboard/controller input handling.
- Added **SwapLock** hotkey cycling & validation, batch save active looks, deferred reload notifications (`F10`), confirmed reload replay safety, and global workspace hotkeys with on-screen notice feedback.
- Added **INI Save-State Auto-Persist**, safe 3DMigoto flow-control repair & backup restore, multi-INI merge, Windows-1252 encoding support, component/cycle analysis, and **ShaderFixes** install/uninstall tracking.

### Storage Optimizer, Cold Storage & Maintenance

- Added **Cold Storage** compression (`Gzip` / `Zstd`) and restore for idle `DISABLED` mods with overview metrics, crash-safe atomic staging, and lock recovery.
- Upgraded **Storage Optimizer** duplicate detection (cross-mod & internal asset NTFS hardlinking, durable batch resolve), **Space Explorer / Check Larger Mods** treemap, junk/orphan scanner, and empty/sidecar-only folder cleanup routed to the OS Recycle Bin.
- Added **Bisect** conflict finder sessions (start, verdict, finalize) and **Modpack Export** with preview.
- Added **Daily Snapshots** (automatic compressed backups of settings, games, collections, and GameBanana links with 30-day retention and restore) and learned hash management in Maintenance.

### Action History, Undo/Redo & Recovery

- Added durable **Action History** with **Undo/Redo** engines, undo preview, **Manual Checkpoints** (create, restore, delete), INI backup diffing, collection revision history & restore, and delegated rollbacks for Mod Merge, Auto-Variant, Glossy Skin, Body Shape, Texture Tools, and Safe INI Repair.
- Added Top Bar History popover and improved startup recovery/onboarding window controls (drag bar, non-blocking overlay, safe error reporting).

### UI, Themes, Localization & Ecosystem

- Achieved **100% locale parity across 5 languages**: English (`en`), Bahasa Indonesia (`id`), Simplified Chinese (`zh`), Japanese (`ja`), and Korean (`ko`), with unused key cleanup and complete i18n lint compliance.
- Added built-in & custom **JSON Theme Import** (including Light, Dark Onyx, Sakura Night, Emerald Studio) and live theme switching.
- Refactored Mods Manager, Dashboard, Collections, Discover, Settings, and page skeletons for smoother virtualization (`10,000+` mods), responsive layouts, and splash/welcome motion polish.
- Added **Astro Landing Page** (`landing/`) showcasing EMMM's full workflow, screenshots, FAQ, Ko-fi support strip, and motion polish.
- Added **GPL-3.0-only** `LICENSE`, `PRIVACY.md`, `TERMS.md`, and SignPath code-signing policy documentation.

### Security, Quality & Verification

- Hardened download/path/archive security, updated RustSec dependency audit policy for Windows release builds (23 bounded, owned, expiring exceptions reviewed 2026-12-25 including `RUSTSEC-2026-0192` and `RUSTSEC-2026-0717`), and fixed `--all-features` compilation (`watcher_verification`).
- Cleared **all 122 Rust clippy errors** (`cargo clippy --all-targets --all-features -- -D warnings` passes with 0 warnings) and brought `pnpm verify:frontend` (`prettier`, `eslint`, `eslint:arch`, `i18n:lint`, `tsc`, `typecheck:e2e`, script tests, and all **343/343 Vitest suites**) to green.
- Fixed keyword normalization bug in `menuHeuristics.ts` (strip prefixes before camelCase split and exclude pure numeric tokens).

---

## 2.0.2 — 2026-10-20

- Windows installer release preparation and build/CI alignment updates.
- Bounded RustSec exception policy and release audit artifact retention.

## 2.0.1 — 2026-10-18

- Release updater workflow fix (`uploadUpdaterJson`), generated lint output exclusions, and Node/Windows test temp-path alignment.
- Added unsigned installer / SignPath signing disclosure in release documentation.

## 2.0.0 — 2026-10-17

First public EMMM 2.0 release.

- Manage GIMI, SRMI, ZZMI, WWMI, and EFMI mod libraries across existing folders.
- Import and classify mod folders and ZIP, 7z, and RAR archives with reviewable destination suggestions.
- Browse and edit mod metadata, previews, INI files, favorites, and keybinds; use the optional in-game KeyViewer overlay.
- Save and apply Collections, review changes before applying, and use Safe Mode for classified mods.
- Review duplicate files through Storage Optimizer, with removal routed through the operating system Recycle Bin.
- Install optional signed catalog-pack updates and receive application updates through the signed Tauri updater.
