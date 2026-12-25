# Third-Party Notices & References

EMMM2 is licensed under **GNU General Public License v3.0 (`GPL-3.0-only`)**.

This document distinguishes between:

1. **Direct dependencies, embedded data tables, and adapted patterns** where attribution/license notices apply.
2. **Design and workflow references** (clean-room re-implementations in EMMM2 with no upstream source code copied).
3. **External assets downloaded on demand** (never bundled in this repository or installer).

> **Note:** References listed below reflect design ideas, documented specifications, or community conventions studied during development. Unbundled game content, artwork, and trademarks remain the property of their respective copyright holders.

---

## 1. Direct Dependencies & Adapted Patterns

- **tree-sitter-migoto (`lupomikti/tree-sitter-migoto`)** — **MIT**
  - Direct Rust crate dependency (`0.9.4`) used for 3DMigoto INI AST diagnostics and syntax highlighting.
  - Repository: https://github.com/lupomikti/tree-sitter-migoto

- **LeoTools (`leotorrez/LeoTools`)** — **MPL-2.0**
  - Reference for curated runtime helper library downloads (`ORFix.ini`, `ORFixAPI.ini`, `Region.ini`, `Offset.ini`, `TextureDebugger.ini`), legacy hash-swap tables (`ini_patchers/legacy_hash_fixes.rs`), and the `Animation.ini` speed-controller workflow (`mod_merger/animation.rs`).
  - Repository: https://github.com/leotorrez/LeoTools

- **GI-Model-Importer (`SilentNightSound/GI-Model-Importer`)** — **GPL-3.0**
  - Reference for Global ↔ CN character hash and vertex-group remap tables (`ini_patchers/global_cn_data.rs`).
  - Repository: https://github.com/SilentNightSound/GI-Model-Importer

- **XXMI-Menu-Maker (`XingNian-www/XXMI-Menu-Maker`)** — **MIT**
  - Reference for 3DMigoto INI section taxonomy (`ini/merge/spec.rs`) and menu icon/column heuristics (`src/shared/lib/menuHeuristics.ts`).
  - Repository: https://github.com/XingNian-www/XXMI-Menu-Maker

- **3dmigoto-merger (`Satan-23333/3dmigoto-merger`)** — **GPL-3.0**
  - Workflow reference for repairing external `merged.ini` asset paths (`mod_merger/repair.rs`).
  - Repository: https://github.com/Satan-23333/3dmigoto-merger

- **QuickImportXXMI (`Seris0/QuickImportXXMI`)** — **MIT**
  - Reference for character/skin alias normalization, diffuse texture fallback ordering, and `trianglestrip` decoding pattern.
  - Repository: https://github.com/Seris0/QuickImportXXMI

- **blender-3dmigoto-importer (`Lonelyplanet2005/blender-3dmigoto-importer`)** — **MIT**
  - Reference for DDS DX10 header probing, texture format-token filtering, and UV area-correlation / `u16_split` decoding.
  - Repository: https://github.com/Lonelyplanet2005/blender-3dmigoto-importer

- **AnimeStudio (`Escartem/AnimeStudio`)** — **MIT**
  - Reference for solo-alpha grayscale RGBA channel inspection (`textureChannels.ts`), 3D viewer diagnostic modes (`ReNormal`, 3-state wireframe, `COLOR0`, pan/reset), read-only DDS header inspection (`dds_inspector.rs`), and blob-SHA metadata caching (`3dm-catalog-asset/scripts/maintain-runtime-targets.mjs`).
  - Repository: https://github.com/Escartem/AnimeStudio

---

## 2. Conceptual & Workflow References (No Upstream Source Code Copied)

The following projects informed architecture, UX, diagnostics, or shader concepts implemented independently in EMMM2:

- **Blender-StellarToon (`festivities/Blender-StellarToon`)** — **GPL-3.0**
  - Conceptual reference for Hoyo `LightMap` channel unpacking and stepped cel shading response in `webGpuMaterials.ts`.
  - Repository: https://github.com/festivities/Blender-StellarToon

- **HoyoToon (`Hoyotoon/HoyoToon`)** — **GPL-3.0**
  - Conceptual reference for toon ramp thresholding. No Unity shader code, binaries, or game ramp/matcap textures are bundled.
  - Repository: https://github.com/Hoyotoon/HoyoToon

- **3DMigoto Mod Viewer (`drelymk/mod_viewer`)** — **GPL-3.0** _(historical reference; external integration removed)_
  - External executable integration was completely removed from EMMM2. Retained solely as conceptual reference for built-in `mod3d` material profile naming (`gimi_toon`, `srmi_toon`, `zzmi_packed`, `wwmi_normal_data`), key-light indicator idea (`webGpuEngine.ts`), and mood preset structure.
  - Repository: https://github.com/drelymk/mod_viewer

- **MenuCreator (`NurarihyonMaou/MenuCreator`) & SinsOfSeven community HLSL pattern** — **Unlicensed / verify terms**
  - Reference for aspect-aware KeyViewer sizing, pagination, and `draw_2d.hlsl` quad shader structure (`card_shader.rs`). No `NuraThings` assets are bundled; EMMM2 uses its own self-contained HLSL shader isolated on `IniParams[94..95]`.
  - Repository: https://github.com/NurarihyonMaou/MenuCreator

- **JASM (`Jorixon/JASM`)** — **GPL-3.0** — Workflow reference for CLI game switching, collection locking/relinking, modpack export, single-select toggle, and cache caps.
  - Repository: https://github.com/Jorixon/JASM

- **JiggleForge (`wlytsgd2/JiggleForge`)** — **GPL-3.0** — Reference for marker coexistence guards, patch backup manifest structure, loader-root validation, and install integrity verification.
  - Repository: https://github.com/wlytsgd2/JiggleForge

- **XXMI-Mod-Manager (`782838/XXMI-Mod-Manager`)** — **GPL-3.0** — Reference for byte-level cycle key rebinding, Union-Find component grouping, shared-delete reads, and collision suffix incrementing.
  - Repository: https://github.com/782838/XXMI-Mod-Manager

- **Mods-Manager-for-3Dmigoto (`XiaoLinXiaoZhu/Mods-Manager-for-3Dmigoto`)** — **GPL-3.0** — Reference for multi-monitor window bounds clamping, card cover drop, compact density mode, humanized `VK_*` labels, and collection drift UX.
  - Repository: https://github.com/XiaoLinXiaoZhu/Mods-Manager-for-3Dmigoto

- **nahida-desktop (`myparsleycat/nahida-desktop`)** — **GPL-3.0** — Reference for dual-key persistent var indexing, ReShade load-order diagnostics, and pre-launch guards.
  - Repository: https://github.com/myparsleycat/nahida-desktop

- **mod_dini (`SilvVF/mod_dini`)** — **Unlicense** — Reference for retexture-only diagnostics, mouse button keybind capture, per-mod NSFW override, theme CSS sanitization, and log drawer UX.
  - Repository: https://github.com/SilvVF/mod_dini

- **Hestia (`HenryNugraha/Hestia`)** — **AGPL-3.0** — **Clean-room design reference only.** Zero code copied and zero runtime dependency on external Hestia services.
  - Repository: https://github.com/HenryNugraha/Hestia

- **FlairX Mod Manager (`Jank8/FlairX-Mod-Manager`)** & **No-Reload-Mod-Manager (`Aglglg/No-Reload-Mod-Manager`)** _(verify upstream SPDX license before release)_ — Workflow and UX references (log redaction, smart crop, segmented HTTP download, overlay/gamepad, namespace rename, INI block repair, admin elevation warning).

---

## 3. External Assets Fetched on Demand (Not Bundled)

These repositories are contacted only when a user explicitly initiates a download inside EMMM2. Their assets are never committed to this repository or packaged in releases:

- `zeroruka/GI-Assets` (optional GIMI base face `.fbx` & diffuse texture fetch)
- `SilentNightSound/GI-Model-Importer-Assets` & `SilentNightSound/SR-Model-Importer-Assets` (optional mirror fallback)

---

## 4. Core Modding Ecosystem

- **3Dmigoto (`bo3b/3Dmigoto`)** — https://github.com/bo3b/3Dmigoto
- **XXMI Launcher (`SpectrumQT/XXMI-Launcher`)** — https://github.com/SpectrumQT/XXMI-Launcher
