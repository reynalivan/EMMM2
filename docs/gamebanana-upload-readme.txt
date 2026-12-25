+==========================================================================+
| READ THIS FIRST                                                          |
| THIS ZIP CONTAINS DOWNLOAD LINKS, CHANGELOG & INFORMATION ONLY.          |
| IT DOES NOT CONTAIN THE EMMM APPLICATION OR WINDOWS INSTALLER.           |
+==========================================================================+

EMMM v3.0.0 — 3DMigoto Mods Studio for Windows
==============================================

EMMM is a free, open-source Windows desktop studio for GIMI, SRMI, ZZMI, WWMI,
and EFMI mod libraries. Download, organize, customize in 3D, optimize storage,
and switch outfits in one local app — while keeping your own folders on disk.

+-- OFFICIAL LINKS --------------------------------------------------------+
Website & Landing Page : https://reynalivan.github.io/EMMM2/
GitHub Repository      : https://github.com/reynalivan/EMMM2
Windows Downloads      : https://github.com/reynalivan/EMMM2/releases
Support Development    : https://ko-fi.com/reynalivan
+--------------------------------------------------------------------------+

This GameBanana ZIP contains this README only. It does not bundle an installer,
game files, mods, or catalog packs. Check the Releases page for the latest
published Windows build, or build directly from source using the repo README.

Note: The optional catalog-pack.zip is no longer bundled on GameBanana.
To use catalog-assisted matching, manage packs directly inside EMMM under
Settings > Extensions > Catalog Assets.

What's New in v3.0.0 (2026-12-25)
---------------------------------

• Local AI Assistant Bridge (MCP):
  Built-in stdio MCP server (`emmm.exe --mcp-stdio` and standalone `emmm-mcp`)
  with 159 tools (68 read-only + 91 guarded mutations: 84 workspace + 7 INI
  cleanup), Windows user-only Named Pipe ACLs, unified cross-process audit log
  (`mcp-audit.jsonl`), `dry_run` / `confirm=true` guardrails, concurrent
  JSON-RPC dispatch, theme JSON import, and an in-app Settings setup guide for
  Claude Desktop, Cursor, Antigravity, and Codex.

• Optional AI Match Helper:
  Double-check uncertain mod folders with your own OpenAI-compatible local or
  hosted endpoint. Off by default; API keys stay encrypted in the Windows
  Credential Vault.

• Storage Optimizer, Tooling & Recovery:
  Expanded Storage Optimizer with Check Larger Mods visual treemap and
  transparent in-place compression, hardened Cold Storage (.zst) archive and
  restore flows, daily profile/database snapshots, tooling rollbacks (mod merge,
  auto-variant, glossy skin, body shape, texture backups, safe INI repair),
  duplicate resolution, and empty mod folder cleanup.

• Mods Studio & 3D Viewer Upgrades:
  Live Tan & Skin controls (fair to deep tan, Undertone, Smooth to Oil gloss,
  contour), separate Wet & Cloth finishes (Off to Soaked droplets, Matte /
  Satin / Latex / Metallic, auto-cluster stocking materials), 3D Body Shape
  deform with anti-clip smoothing, multi-layer Recolor, Mod Doctor (4K -> 2K),
  and 3D Lighting Studio presets + Batch 3D Cover Generator.
  (Mods Studio 3D editing currently supports GIMI, SRMI, ZZMI, and HIMI.)

• Automation, KeyViewer & In-Game Overlay:
  KeyViewer HUD (`F7`) `card_image` renderer cache and paging fixes, updated
  Floating Mod Window (`Alt+W`) layout and XInput gamepad config, plus hardened
  hotkey and deferred-reload diagnostics.

• UI, Performance & Full 5-Locale Parity:
  Skeleton states and fluid virtualized layouts for 10,000+ mods, custom JSON
  themes, upgraded Splash & Welcome motion, and 100% locale parity across
  English (EN), Indonesian (ID), Simplified Chinese (ZH), Korean (KO), and
  Japanese (JA).

• Security & Governance:
  Reviewed Windows RustSec dependency audit policy, GPL-3.0 license, Privacy
  Policy, Terms of Use, and SignPath open-source signing policy docs.

Previous Release: v2.0.0 (2026-10-17)
-------------------------------------
• Initial EMMM 2.0 rebuild: flexible multi-location mod libraries, Smart Import
  (ZIP/7z/RAR), Discover & Built-in Browser, Collections & Safe Mode (F5),
  KeyViewer HUD (F7), live file watcher, and Storage Optimizer duplicates.

Install EMMM
------------

1. Open the Windows Downloads link above and pick the latest published release.
2. Download the Windows `.msi` installer and verify it against `SHA256SUMS.txt`:
   Get-FileHash .\EMMM_*.msi -Algorithm SHA256
3. Launch EMMM and run Auto-Detect for XXMI Launcher, or map your game and
   Mods folder paths manually.
4. Keep your existing folder structure — EMMM uses the native `DISABLED ` prefix
   on disk and sends removed mods to the Windows Recycle Bin.
5. (Optional) Manage catalog packs under Settings > Extensions > Catalog Assets.

Security & SmartScreen Notice
-----------------------------

Current installers are unsigned while free open-source code signing via
SignPath Foundation is pending approval. Verify downloads against
`SHA256SUMS.txt` on each GitHub Release, or build from source.
EMMM is always free; any paid download offer is unauthorized.

Credits & Open-Source Acknowledgements
--------------------------------------

Full notices are available in THIRD_PARTY_NOTICES.md in the repository:
• 3Dmigoto (bo3b/3Dmigoto) & XXMI Launcher (SpectrumQT/XXMI-Launcher)
• tree-sitter-migoto (lupomikti/tree-sitter-migoto, MIT)
• LeoTools (leotorrez/LeoTools, MPL-2.0)
• GI-Model-Importer (SilentNightSound/GI-Model-Importer, GPL-3.0)
• AnimeStudio (Escartem/AnimeStudio, MIT)
• XXMI-Menu-Maker (XingNian-www/XXMI-Menu-Maker, MIT)
• QuickImportXXMI (Seris0/QuickImportXXMI, MIT)
• 3dmigoto-merger (Satan-23333/3dmigoto-merger, GPL-3.0)
• Blender-StellarToon (festivities/Blender-StellarToon, GPL-3.0)
• blender-3dmigoto-importer (Lonelyplanet2005/blender-3dmigoto-importer, MIT)

Independence & Credits
----------------------

EMMM is an independent third-party project. It is not affiliated with, endorsed
by, or sponsored by any game, game developer, publisher, or platform mentioned.
EMMM does not bundle or redistribute games, mods, or catalog packs.
Featured demo screenshot mod: Afterlife Riff Hu Tao by Dasbirb
(https://gamebanana.com/mods/562439).
