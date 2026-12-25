# EMMM2 Local AI MCP Server (`emmm-mcp`)

EMMM2 includes a built-in local Model Context Protocol (MCP) server via **`emmm.exe --mcp-stdio`** (no `externalBin` sidecar required) as well as the standalone `emmm-mcp.exe` binary for development. AI assistants can inspect your 3DMigoto mod library, diagnose conflicts and broken `.ini` files, check keybindings, manage themes via JSON, and optionally run guarded changes through EMMM2's `MutationCoordinator`.

Nothing is sent over the internet.

## Quick Setup

1. Open **EMMM2 → Settings → Extensions → AI Assistant Bridge (MCP)**.
2. Turn on **Allow AI assistants to connect**.
3. Choose your client preset (**Claude Desktop**, **Cursor / Antigravity**, or **Codex (TOML)**) and click **Copy Setup Config**.
4. Paste the config into your client's config file:
   - **Claude Desktop (Windows):** `%APPDATA%\Claude\claude_desktop_config.json`
   - **Cursor / Antigravity:** `%USERPROFILE%\.cursor\mcp.json`
   - **Codex CLI:** `%USERPROFILE%\.codex\config.toml`
5. Restart or reload your AI client.

## Verifying the Server

Run a quick check in PowerShell:

```powershell
& "<path-to-emmm.exe>" --mcp-self-check
# or with the standalone dev binary:
.\src-tauri\target\debug\emmm-mcp.exe --self-check
```

## Security Model & Scopes

- **Read-Only by Default:** 38 read-only tools are exposed (direct read-only WAL SQLite & canonical-contained FS reads, plus live read-only queries via the bridge for `search_master_db`, `preview_undo_action`, `get_cold_storage_overview`, `list_mod_backups`, and `get_mod_inbox`).
- **Dual Opt-In for Mutations:** 15 mutating/write tools require both the Settings toggle **and** the `--allow-mutations` CLI flag:
  - `allow_mutations` (Workspace scope, 11 tools): `toggle_mod`, `toggle_mod_safe`, `apply_collection`, `set_safe_mode`, `update_mod_metadata`, `create_manual_checkpoint`, `set_theme`, `import_theme_json`, `create_collection`, `save_collection_changes`, `undo_action`.
  - `allow_ini_mutations` (INI Cleanup & Write scope, 4 tools): `prune_noop_switches`, `write_mod_ini`, `apply_safe_ini_repair`, `apply_multi_ini_merge`.
- **Strong Write Guardrails (`write_mod_ini`, `apply_safe_ini_repair`, `apply_multi_ini_merge`):**
  - Require either `dry_run: true` (preview diff/delta without modifying disk) **or** `confirm: true` (explicit approval after preview).
  - Canonical containment inside the game's `Mods` root (`.ini`-only, rejects `..` and symlink/junction escapes).
  - `write_mod_ini` enforces a `256 KiB` size cap, rejects NUL bytes, writes an automatic `.ini.mcp-bak` backup via atomic write, and runs under `OperationLock` + `WatcherState.suppressor`.
- **Dry-Run Support:** `toggle_mod`, `prune_noop_switches`, `import_theme_json`, `write_mod_ini`, `apply_safe_ini_repair`, and `apply_multi_ini_merge` accept `dry_run: true` even when mutations are disabled.
- **Explicit Exclusions:** Browser cookies/downloads, `launch_game` (`runas`), app updater, hard deletes, and OS keyring / AI API keys are never exposed via MCP.
- **Unified Audit Log & History Tagging:** Tool calls from both stdio and the live bridge are logged to `<app_data_dir>/mcp-audit.jsonl` (capped at 100 entries) and displayed under **Recent AI Activity** in Settings. Mutations executed via the live bridge also record an `mcp:<tool_name>` audit entry in EMMM2's Action History.

## Distribution (No `externalBin` Needed)

Because `emmm.exe` handles `--mcp-stdio` and `--mcp-self-check` before launching the GUI/WebView2, standard MSI releases work out of the box with a single executable and zero `externalBin` sidecar overhead. If a standalone `emmm-mcp.exe` is placed next to `emmm.exe`, **Settings → Extensions** automatically prefers it.
