# Direct Loader Setup Guide

Use **Direct Loader** as an optional second launch option alongside **XXMI Launcher** — without moving, copying, or duplicating your `Mods` folder.

![Direct Loader Setup — 4 quick steps](../images/direct-loader-setup.jpg)

---

## 4 Quick Steps

### 1. Download 3DMigoto into a separate folder

Download the standalone loader from the official repository:

- [Official 3DMigoto Releases (`bo3b/3Dmigoto`)](https://github.com/bo3b/3Dmigoto/releases)

Extract it into its **own folder** (separate from `XXMI Launcher\GIMI\`) so future XXMI updates never overwrite it:

```text
E:\Data\
 ├── XXMI Launcher\GIMI\
 │    ├── Core\                    ← Managed by XXMI (leave untouched)
 │    └── Mods\                    ← Your single shared Mods folder
 └── 3dmigoto\                     ← Standalone loader folder
      ├── 3DMigoto Loader.exe
      ├── d3d11.dll
      ├── d3dx.ini
      └── Mods\
           └── BufferValues\       ← Optional helpers go here (Step 2)
```

> **Important:** Make sure `loader =` inside `3dmigoto\d3dx.ini` is either removed/commented or matches `3DMigoto Loader.exe` (not `XXMI Launcher.exe`).

### 2. Add required helper files (`ORFix` & `TexFX`)

Without these files, many character mods show broken outlines, reflections, or transparency in **Direct Loader**. Download them from their official repos:

- [ORFix (`leotorrez/LeoTools`)](https://github.com/leotorrez/LeoTools) — `ORFix.ini` & `ORFixAPI.ini`
- [TexFX (`SinsOfSeven/TexFx`)](https://github.com/SinsOfSeven/TexFx/releases) — `TexFx-main\`

Place them inside **`3dmigoto\Mods\BufferValues\`** — **not** inside XXMI's shared `Mods\` folder (XXMI already bundles them under `Core\`).

### 3. Keep your `Mods` folder where it is

You do **not** need to move, copy, or create junctions/symlinks for your mods.

- EMMM automatically connects `3dmigoto\d3dx.ini` to your shared `Mods` folder behind the scenes (creating a backup at `d3dx.ini.emmm.bak`).
- Works on **same drive** (relative path), **different drive** (absolute path), and on both **NTFS** and **exFAT**.

### 4. Select **Direct Loader** & Play

1. Click the dropdown arrow next to **Play** (**Play ▼ → Direct Loader**).
2. Complete the guided 3-step setup wizard (loader path → required helper check → start preference).
3. Click **Save & Play**.
4. Next time you want Direct mode, click **Play ▼ → Direct Loader** (normal **Play** stays on your default mode).

---

## Quick Troubleshooting

- **Loader says "Success" but no mods show up:** Open `3dmigoto\d3d11_log.txt` and check `[Include]` — confirm your shared `Mods\` folder appears under `Searching "..."`.
- **Mods show glitches/duplicate warnings in XXMI:** Make sure `ORFix.ini` / `ORFixAPI.ini` / `TexFx-main` are **only** inside `3dmigoto\Mods\BufferValues\`, not inside `XXMI Launcher\GIMI\Mods\BufferValues\`.
- **Want to play without mods temporarily?** Use **Play ▼ → Launch Vanilla (No Mods)**, then click **Restore Mods** when done (auto-restores on game exit too).

> **Note:** EMMM only organizes local mod folders and launches user-selected executables. It does not bundle, mirror, or auto-download third-party DLLs, and does not modify game memory or bypass anti-cheat systems.
