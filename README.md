<div align="center">

<img src="landing/public/favicon.svg" alt="EMMM Logo" width="76" height="76" />

# EMMM — 3DMigoto Mods Studio

**The most complete 3DMigoto Mods Studio ever built.**  
Download, organize, customize in 3D, and switch outfits in one local Windows app.

[![Platform](https://img.shields.io/badge/Windows-10%20%26%2011-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/reynalivan/EMMM2/releases)
[![Stack](https://img.shields.io/badge/Tauri%20v2-Rust%20%2B%20React-3898ff?style=for-the-badge&logo=rust&logoColor=white)](#architecture)
[![License](https://img.shields.io/badge/License-GPL--3.0-22c55e?style=for-the-badge)](LICENSE)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-f59e0b?style=for-the-badge&logo=ko-fi&logoColor=white)](https://ko-fi.com/reynalivan)

[Website](https://reynalivan.github.io/EMMM2/) · [Download Releases](https://github.com/reynalivan/EMMM2/releases) · [Features](#why-emmm) · [Build from Source](#setup) · [Security & Policies](#security-and-antivirus-verification)

<br />

<img src="landing/public/screenshots/mods-studio-hero.webp" alt="EMMM Mods Studio showing live 3D character preview, presets, variants, and editing controls" width="100%" />

<sub>
Featured mod: <a href="https://gamebanana.com/mods/562439">Afterlife Riff Hu Tao by Dasbirb (GameBanana #562439)</a> — shown for demonstration only. EMMM does not bundle or redistribute any mods or game content.<br />
Supported 3DMigoto libraries: <b>GIMI · SRMI · ZZMI · WWMI · EFMI</b> &nbsp;|&nbsp; Live languages: <b>EN · ID · ZH · KO · JA</b>
</sub>

</div>

---

> EMMM is an independent, free, open-source third-party project. It is not affiliated with, endorsed by, or sponsored by any game, game developer, publisher, or platform mentioned in this repository.

## Why EMMM

Turn your mod folder into a **live 3D studio**. Download. Sort. Recolor. Optimize. Switch. No scripts, no tab juggling — just play.

| Pillar                   | What it does                                                                                |
| :----------------------- | :------------------------------------------------------------------------------------------ |
| **Zero folder lock-in**  | Keep nested folders untouched on disk. `DISABLED ` prefixes stay native to 3DMigoto.        |
| **100% non-destructive** | Automatic backups before every Studio edit, Windows Recycle Bin safety, and `Ctrl+Z` undo.  |
| **All-in-one studio**    | Replaces separate downloaders, renamers, texture tools, overlays, and duplicate finders.    |
| **Built for scale**      | Parallel Rust backend, live filesystem watcher, and virtualized grids for **10,000+ mods**. |
| **Local & open source**  | 100% offline-first with zero tracking. Optional local MCP bridge & bring-your-own AI.       |

---

## Mods Studio & Live 3D Viewer

Edit characters right inside EMMM with real-time 3D preview and automatic original backups.

<table>
  <tr>
    <td width="50%">
      <img src="landing/public/screenshots/mods-studio-skin.webp" alt="Mods Studio Tan and Skin tone, gloss, and contour controls" width="100%" />
      <p align="center"><sub><b>Tan &amp; Skin</b> — Fair to deep tan, Warm/Neutral/Cool undertones, Smooth to Oil gloss (Lv 1–5), and contour.</sub></p>
    </td>
    <td width="50%">
      <img src="landing/public/screenshots/mods-studio-body-shape.webp" alt="Mods Studio 3D Body Shape proportion sliders" width="100%" />
      <p align="center"><sub><b>3D Body Shape</b> — Live Chest, Waist, Hips, and Thighs sliders with anti-clip smoothing &amp; bounce preview.</sub></p>
    </td>
  </tr>
</table>

- **Wet & Cloth:** Layer Off → Mist → Sweaty → Soaked droplets, switch Matte/Satin/Latex/Metallic fabric finishes, and auto-cluster stocking materials.
- **Recolor:** Click-to-pick Hair, Outfit, and Custom layers directly on 3D while protecting skin, eyes, and gold accents; save multi-variants with in-game cycle hotkeys.
- **Layers & Keys:** Lock startup outfit toggles across restarts and scope hotkeys per character so shortcuts never clash.
- **Mod Doctor:** Shrink heavy 4K/8K textures to 2K to save VRAM, combine variants cleanly, or restore original backups in one click.
- **3D Lighting Studio:** Switch Studio, Outdoor, Sunset, and Night presets, inspect Front/Side/Back + Pose/Idle, autofill missing faces, and batch-generate 3D mod covers.

---

## Bring Mods In From Anywhere

Auto-locate XXMI Launcher, installed games, and existing mod folders in seconds — then pull mods cleanly from any source.

<table>
  <tr>
    <td width="50%">
      <img src="landing/public/screenshots/discover-gamebanana.webp" alt="EMMM GameBanana Discover with Safe Mode blur and auto-updates" width="100%" />
      <p align="center"><sub><b>GameBanana Discover &amp; Built-in Browser</b> — Safe Mode blur, auto-update checks, and external mod sites in one connected browser.</sub></p>
    </td>
    <td width="50%">
      <img src="landing/public/screenshots/smart-classification.webp" alt="EMMM Smart Import review matching archives and folders with duplicate flags" width="100%" />
      <p align="center"><sub><b>Smart Import &amp; Match Existing</b> — Drop folders or password-protected ZIP/7z/RAR archives; flags duplicates and matches in place.</sub></p>
    </td>
  </tr>
</table>

- **Downloads Queue & Mod Inbox:** Control download speed limits inside EMMM, or keep downloading with Chrome/Firefox/Edge into your **Mod Inbox** folder for 1-click sorting.
- **Smart Matching:** Locates mod roots inside nested packs using INI hashes, catalog aliases, and folder clues — always asking for review before moving anything.

---

## Your Folders Stay Yours (Mods Manager)

Visual power across **GIMI, SRMI, ZZMI, WWMI, and EFMI** without changing your disk layout.

<table>
  <tr>
    <td width="50%">
      <img src="landing/public/screenshots/gimi-library.webp" alt="EMMM Mods Manager GIMI library with character sidebar and mod grid" width="100%" />
      <p align="center"><sub><b>Existing Library &amp; Live Sync</b> — File Explorer edits sync live; filter across 10,000+ mods with <code>Ctrl+K</code>.</sub></p>
    </td>
    <td width="50%">
      <img src="landing/public/screenshots/randomizer-gacha.webp" alt="EMMM Smart Randomizer Mods Gacha modal" width="100%" />
      <p align="center"><sub><b>Randomizer Mods (Gacha)</b> — Roll fresh outfits by category, lock favorites, and auto-backup before applying.</sub></p>
    </td>
  </tr>
</table>

- **Nested Folders & Modpacks:** Open multi-variant packs with breadcrumbs without flattening folders.
- **Bulk Actions & Covers:** Toggle, tag, merge, export modpacks, paste covers from clipboard, or batch-crop together.

---

## In-Game Control, Safety & Diagnostics

<table>
  <tr>
    <td width="50%">
      <img src="landing/public/screenshots/home-key-mapping.webp" alt="EMMM Home Key Mapping and KeyViewer HUD F7 overlay" width="100%" />
      <p align="center"><sub><b>KeyViewer HUD (<code>F7</code>) &amp; Floating Overlay (<code>Alt+W</code>)</b> — See mod hotkeys on Home or in-game with XInput Gamepad support.</sub></p>
    </td>
    <td width="50%">
      <img src="landing/public/screenshots/diagnostics.webp" alt="EMMM Diagnostics scanning helper addons, broken configs, heavy mods, and conflicts" width="100%" />
      <p align="center"><sub><b>Diagnostics</b> — Catches missing helper libs, corrupt INIs, heavy VRAM hogs, hash conflicts, plus Step-by-Step Bisect Finder.</sub></p>
    </td>
  </tr>
</table>

- **Safe & Unsafe Loadouts (`F5`):** Keep **Stream Safe** and **Full Custom** collections ready and switch live (`Shift+F5` / `Ctrl+F5`).
- **History, Checkpoints & Backups (`Ctrl+Z`):** Undo edits cleanly, restore snapshots, or export setups to a new PC.

---

## Storage Optimizer

Reclaim gigabytes safely without breaking active mods.

<img src="landing/public/screenshots/storage-optimizer-larger-mods.webp" alt="Storage Optimizer Check Larger Mods visual treemap and transparent compression" width="100%" />

- **Duplicates:** Group identical or similar folders by confidence (`High` / `Medium` / `Low`) to Keep, Ignore, Trash, or Hardlink.
- **Optimize:** Shrink oversized 4K/8K textures to 2K, share identical internal assets, compress previews, and clean dead INI references.
- **Archive (Cold Storage):** Pack idle mods into compact `.zst` archives and restore them in 1 click anytime.
- **Cleanup & Check Larger Mods:** Sweep junk, old backups, empty folders, and `FrameAnalysis-*` dumps, or inspect a visual storage treemap with transparent in-place folder compression.

---

## Extensions, Local MCP, Optional AI & Personalization

<table>
  <tr>
    <td width="50%">
      <img src="landing/public/screenshots/settings-extensions.webp" alt="EMMM Settings Extensions with 3D Face Autofill, Catalog Assets, MCP Bridge, and AI Integration" width="100%" />
      <p align="center"><sub><b>Extensions, Local MCP &amp; Optional AI</b> — Connect Claude, Cursor, Antigravity, or Codex locally (read-only default) or bring your own AI endpoint stored in Windows Credential Vault.</sub></p>
    </td>
    <td width="50%">
      <img src="landing/public/screenshots/settings-theme-sakura.webp" alt="EMMM Sakura Night custom JSON theme and live language switching" width="100%" />
      <p align="center"><sub><b>Themes &amp; 5 Live Languages</b> — Built-in Dark/Light &amp; custom JSON themes plus instant EN, ID, ZH, KO, and JA switching.</sub></p>
    </td>
  </tr>
</table>

---

## Architecture

EMMM is a **Tauri v2** desktop application pairing a **React 19 + TypeScript** frontend (TanStack Query, Zustand, TanStack Virtual) with a parallel **Rust** backend owning filesystem operations, archive extraction, hashing, texture/mesh editing, SQLite indexing, and live file watching.

1. **Filesystem is truth:** The `DISABLED ` folder prefix on disk determines enabled state.
2. **SQLite is a fast cache:** Indexes metadata for instant search without locking your folders.
3. **Non-destructive by design:** Studio edits back up originals automatically; deletes go to Windows Recycle Bin.

<details>
<summary><b>Repository layout, Catalog data &amp; Build from source</b></summary>

### Repository layout

```text
src/             React application (Studio, 3D Viewer, Discover, Browser, Library, Overlay)
src-tauri/       Rust services, database, texture/mesh tooling, and Tauri shell
landing/         Static Astro landing page deployed to GitHub Pages
tests/e2e/       WebdriverIO native desktop end-to-end tests and screenshot capture
docs/            Requirements, test cases, architecture notes, and history
scripts/         Development and release helpers
```

### Catalog data

EMMM supports an optional catalog pack for known identities, aliases, hashes, metadata/images, and reviewed KeyViewer runtime targets. Open **Settings → Extensions → Catalog Assets** to review and install a local `catalog-pack.zip` or check for signed updates.

### Prerequisites

- Windows 10 / 11 (required for native desktop workflow)
- Node.js 22–24 + Corepack (`pnpm` 11.19.0)
- Rust stable & Cargo
- `vcpkg` (`VCPKG_ROOT`) with `libarchive` triplet for native `compress-tools` builds (or run `pnpm native:prepare`)
- Optional sibling checkout of `3dm-catalog-asset` (or set `EMMM_DEV_CATALOG_SOURCE`) for isolated `pnpm tauri dev` catalog assets

### Setup

```powershell
# Validate runtimes, install locked frontend deps, and fetch Cargo crates
.\setup.ps1

# Start the native desktop app
pnpm tauri dev
```

Copy `.env.example` to `.env` only when needed for local GameBanana or observability integration. Keep `.env` local.

### Common commands

| Command                                             | Purpose                                               |
| :-------------------------------------------------- | :---------------------------------------------------- |
| `pnpm dev`                                          | Start the frontend-only Vite server.                  |
| `pnpm tauri dev`                                    | Start the desktop application with the native bridge. |
| `pnpm build`                                        | Type-check and build the frontend.                    |
| `pnpm tauri build`                                  | Create the desktop application bundle.                |
| `pnpm test --run`                                   | Run the Vitest suite once.                            |
| `pnpm test:e2e`                                     | Run WebdriverIO native desktop end-to-end tests.      |
| `pnpm verify`                                       | Run full frontend and backend verification checks.    |
| `pnpm lint` / `pnpm lint:arch`                      | Run ESLint and architecture boundary checks.          |
| `pnpm format`                                       | Format supported files with Prettier.                 |
| `cargo test --manifest-path src-tauri/Cargo.toml`   | Run Rust unit tests.                                  |
| `cargo clippy --manifest-path src-tauri/Cargo.toml` | Run Rust static analysis.                             |

</details>

## Documentation

- [Project Introduction](docs/intro.md) · [Technical Reference (TRD)](docs/trd.md) · [Architecture & Relocation Notes](docs/relocation.md) · [Agent & Contributor Guide](AGENT.md)

## Security and antivirus verification

Windows `.msi` releases are currently distributed without an Authenticode code-signing certificate while free open-source signing via [SignPath.io](https://about.signpath.io/) / [SignPath Foundation](https://signpath.org/) is pending approval (see [Code Signing Policy](SIGNING_POLICY.md)).

- **Verify installer integrity** against `SHA256SUMS.txt` on each GitHub Release:
  ```powershell
  Get-FileHash .\EMMM_*.msi -Algorithm SHA256
  ```
- **Report a false positive:** Submit the official release `.msi` as a **Software developer** to [Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) or build from source.
- **Policies:** [Code Signing Policy](SIGNING_POLICY.md) · [Privacy Policy](PRIVACY.md) · [Terms of Use](TERMS.md) · [Third-Party Notices](THIRD_PARTY_NOTICES.md) · [Security Policy](security/README.md) · [License (GPL-3.0-only)](LICENSE)
- **Official channels:** [GitHub](https://github.com/reynalivan/EMMM2) · [Landing Page](https://reynalivan.github.io/EMMM2/) · [Support on Ko-fi](https://ko-fi.com/reynalivan). EMMM is always free; any paid download offer is unauthorized.
