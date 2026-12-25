use crate::modules::mcp::domain::{McpToolSummaryDto, MutationScope, ToolSafety};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy)]
pub struct ToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
}

impl ToolAnnotations {
    pub const READ_ONLY: Self = Self {
        read_only_hint: true,
        destructive_hint: false,
        idempotent_hint: true,
        open_world_hint: false,
    };

    pub const WORKSPACE_MUTATION: Self = Self {
        read_only_hint: false,
        destructive_hint: false,
        idempotent_hint: false,
        open_world_hint: false,
    };

    pub const DESTRUCTIVE_MUTATION: Self = Self {
        read_only_hint: false,
        destructive_hint: true,
        idempotent_hint: false,
        open_world_hint: false,
    };

    pub const INI_MUTATION: Self = Self {
        read_only_hint: false,
        destructive_hint: false,
        idempotent_hint: true,
        open_world_hint: false,
    };

    pub const DESTRUCTIVE_INI_MUTATION: Self = Self {
        read_only_hint: false,
        destructive_hint: true,
        idempotent_hint: true,
        open_world_hint: false,
    };

    pub fn to_json(self) -> Value {
        json!({
            "readOnlyHint": self.read_only_hint,
            "destructiveHint": self.destructive_hint,
            "idempotentHint": self.idempotent_hint,
            "openWorldHint": self.open_world_hint,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub safety: ToolSafety,
    pub scope: MutationScope,
    pub annotations: ToolAnnotations,
    pub input_schema: Value,
}

#[derive(Debug, Clone)]
pub struct ResourceDefinition {
    pub uri: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub mime_type: &'static str,
}

#[derive(Debug, Clone)]
pub struct PromptDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub arguments: Vec<PromptArgument>,
}

#[derive(Debug, Clone)]
pub struct PromptArgument {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

fn ro_tool(name: &'static str, description: &'static str, input_schema: Value) -> ToolDefinition {
    ToolDefinition {
        name,
        description,
        safety: ToolSafety::ReadOnly,
        scope: MutationScope::None,
        annotations: ToolAnnotations::READ_ONLY,
        input_schema,
    }
}

pub fn all_tools() -> Vec<ToolDefinition> {
    vec![
        // ── Core Read-Only Tools ──
        ro_tool(
            "list_games",
            "List configured games, active game ID, Mods root paths, and Safe Mode status.",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_mods",
            "List and search indexed mods for a game with status/object filters and pagination (max 100 per page).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "status": { "type": "string", "enum": ["all", "enabled", "disabled"], "default": "all" },
                    "search": { "type": "string", "description": "Case-insensitive substring match against mod name or folder path." },
                    "object_type": { "type": "string", "description": "Optional object/category filter (e.g. Character, Weapon)." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 50 },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_detail",
            "Inspect a mod's info.json metadata, INI file list, preview image count, and disk status.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "read_mod_ini",
            "Read a .ini file inside a mod folder (canonical containment enforced, capped at 256 KiB).",
            json!({
                "type": "object",
                "required": ["folder_path", "ini_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "ini_path": { "type": "string", "description": "Relative path of the .ini file inside the mod folder." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "analyze_mod_health",
            "Run read-only 3DMigoto Mod Health diagnostics (broken resource refs, namespace issues, syntax warnings).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "scan_conflicts",
            "Detect active hash/resource conflicts across currently enabled mods for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "scan_resource_dedupe",
            "Scan a mod folder for duplicate binary resources (.buf/.dds/.png) and no-op [Key*] INI switches.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_collections",
            "List saved mod collections/loadouts for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_dashboard_summary",
            "Return library overview statistics (total/enabled/disabled/favorite mods, collections, pinned objects).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave A: Keybindings, Game Diagnostics, Catalog & Collection Preview ──
        ro_tool(
            "get_active_keybindings",
            "List all active in-game keybindings and toggles across currently enabled mods for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "search": { "type": "string", "description": "Optional filter by mod name, object, or section name." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "audit_game_mod_diagnostics",
            "Run a game-wide read-only audit of broken/problematic mods and missing managed libraries.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "audit_game_heavy_mods",
            "Identify heavy/high-overhead mods in a game's Mods folder (large textures/buffers).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_objects",
            "List catalog objects (characters, weapons, UI, etc.) for a game with enabled/total mod counts.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "search": { "type": "string", "description": "Optional case-insensitive filter by object name or folder." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 100 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_collection_runtime_state",
            "Inspect which collection is currently active for a game and whether there are unsaved changes.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_apply_collection",
            "Dry-run preview of applying a collection (shows which mods will be enabled/disabled without modifying disk).",
            json!({
                "type": "object",
                "required": ["collection_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave B: History, Checkpoints, Storage Optimizer & INI/Shader Diagnostics ──
        ro_tool(
            "list_action_history",
            "List recent EMMM2 action history entries (toggles, collection applies, INI edits) for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "search": { "type": "string", "description": "Optional search substring." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 30 },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_action_checkpoints",
            "List saved rollback checkpoints for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_space_explorer",
            "Measure disk usage breakdown across mods in a game's Mods root.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "scan_junk_orphans",
            "Scan a game's Mods root for junk/orphan files that can be safely reviewed for cleanup.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "analyze_mod_components",
            "Analyze INI toggle variables, cycles, and part components inside a mod folder.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "detect_mod_shaderfixes",
            "Detect ShaderFixes required by a mod and compare against the game's importer ShaderFixes directory.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave C: Discover Updates & Bounded App Logs ──
        ro_tool(
            "list_mod_updates",
            "List tracked GameBanana mod update statuses for a game (read-only; does not download).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_recent_app_logs",
            "Read the most recent lines from EMMM2's local diagnostic log (bounded to <= 100 lines, redacted).",
            json!({
                "type": "object",
                "properties": {
                    "lines": { "type": "integer", "minimum": 1, "maximum": 100, "default": 50 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_themes",
            "List the active theme, built-in themes (onyx, light, system), and installed custom JSON themes.",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        // ── Wave D: Remaining Domain Coverage ──
        ro_tool(
            "diff_collection_presets",
            "Compare two saved collections/presets and report which mods differ between them.",
            json!({
                "type": "object",
                "required": ["source_collection_id", "target_collection_id"],
                "properties": {
                    "source_collection_id": { "type": "string", "description": "Baseline collection ID." },
                    "target_collection_id": { "type": "string", "description": "Target collection ID to compare against." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_undo_action",
            "Dry-run preview of undoing a specific action history entry (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["history_id"],
                "properties": {
                    "history_id": { "type": "string", "description": "History entry ID from list_action_history." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "search_master_db",
            "Search the Master DB catalog for characters, weapons, skins, and aliases (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "query": { "type": "string", "description": "Search keyword." },
                    "object_type": { "type": "string", "description": "Optional object type filter." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_preferences",
            "Inspect persisted 3DMigoto user preferences/variables for a mod folder.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_runtime_status",
            "Check which configured games are currently running and whether a reload (e.g. F10) is pending.",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_duplicate_report",
            "Fetch the latest completed cross-mod duplicate scan report for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_cold_storage_overview",
            "Inspect cold-storage compression candidates and archives for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "min_idle_days": { "type": "integer", "minimum": 1, "maximum": 3650, "default": 30 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_safe_ini_repair",
            "Preview safe 3DMigoto flow-control repairs for a single mod INI file without modifying disk.",
            json!({
                "type": "object",
                "required": ["relative_ini_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "relative_ini_path": { "type": "string", "description": "Path to the .ini file relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_multi_ini_merge",
            "Preview merging multiple active INI files inside a mod folder into one combined INI without modifying disk.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "output_ini_name": { "type": "string", "description": "Optional merged INI filename." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_mod_backups",
            "List Discover mod update backup archives stored for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_inbox",
            "List pending archives/folders waiting in a game's import inbox (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_import_batches",
            "List recent import batches and their processing statuses.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Optional game ID filter." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_learned_hash_stats",
            "Return the number of adaptive learned object hashes stored for a game.",
            json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "resolve_mod_3d_manifest",
            "Resolve a read-only 3DMigoto mesh, texture, and toggle manifest for a mod folder.",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave E: Move Targets, Match Check & INI Backup Diff ──
        ro_tool(
            "list_move_targets_for_object",
            "List valid destination subfolders/objects when planning to move a mod folder.",
            json!({
                "type": "object",
                "required": ["object_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "object_id": { "type": "string", "description": "Source object ID from list_objects." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "match_check_mod",
            "Run EMMM2's Deep Matcher (Quick -> Full) on a mod folder against Master DB to identify which character/weapon it matches (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "diff_ini_backup",
            "Compare a mod's current INI file against a saved backup generation (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["folder_path", "file_name", "generation"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "file_name": { "type": "string", "description": "INI filename inside the mod folder." },
                    "generation": { "type": "integer", "minimum": 0, "description": "Backup generation index." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave F: Storage Actions, Library Tooling & Discover Read-Only ──
        ro_tool(
            "dup_scan_internal_assets",
            "Scan duplicate internal assets within mod folders for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_mod_merge",
            "Preview merging multiple mod folders into a single cycled mod (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["source_folders", "output_name", "cycle_key"],
                "properties": {
                    "game_id": { "type": "string" },
                    "source_folders": { "type": "array", "items": { "type": "string" } },
                    "output_name": { "type": "string" },
                    "cycle_key": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_auto_variant",
            "Preview auto-variant rules on a game's mods (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["rules"],
                "properties": {
                    "game_id": { "type": "string" },
                    "rules": { "type": "array", "items": { "type": "object" } }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "glossy_skin_status",
            "Read active glossy skin configuration state for a mod folder (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["mod_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "body_shape_status",
            "Read active body shape modification state for a mod folder (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["mod_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "texture_tools_preview_batch",
            "Preview batch texture resize/compression plan for a mod folder (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["target_path", "max_dimension"],
                "properties": {
                    "game_id": { "type": "string" },
                    "target_path": { "type": "string" },
                    "max_dimension": { "type": "integer", "minimum": 64, "maximum": 16384 }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "bisect_get_session",
            "Get the active binary-search bisect troubleshooting session for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_modpack_export",
            "Preview a clean modpack export (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["request"],
                "properties": {
                    "game_id": { "type": "string" },
                    "request": { "type": "object", "description": "ModpackExportRequest payload." }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition {
            name: "discover_check_mod_updates",
            description: "Check GameBanana online for updates to linked mods in a game (requires live EMMM2 bridge).",
            safety: ToolSafety::ReadOnly,
            scope: MutationScope::None,
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                idempotent_hint: true,
                open_world_hint: true,
            },
            input_schema: json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_ids": { "type": "array", "items": { "type": "string" } },
                    "force": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave G: Automation, KeyViewer, Overlay & Reload Read-Only ──
        ro_tool(
            "get_keyviewer_preview",
            "Preview generated KeyViewer INI layout and controls for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_keyviewer_runtime_diagnostics",
            "Inspect KeyViewer runtime diagnostics for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_overlay_state",
            "Read current in-game overlay state, layout mode, and window bounds (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_overlay_keybinds",
            "List harvested overlay keybinds and conflicts for enabled mods in a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_reload_key",
            "Read the active game's 3DMigoto reload key from d3dx.ini (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_pending_game_reload",
            "Check whether a game currently has a pending reload reminder (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        // ── Wave H: 3D Snapshots, Thumbnails & Preview Gallery Read-Only ──
        ro_tool(
            "get_mod_3d_snapshot_path",
            "Check whether a cached 3D snapshot image exists for a mod folder/fingerprint/preset (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["folder_path", "fingerprint", "preset_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "fingerprint": { "type": "string" },
                    "preset_id": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_3d_base_assets_cache_stats",
            "Inspect 3D viewer base-assets cache size and file count (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_thumbnail",
            "Resolve the active thumbnail image path for a mod folder, including catalog fallback (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "list_mod_preview_images",
            "List all preview/thumbnail images inside a mod folder along with their visibility state (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "preview_optimize_plan",
            "Inspect a preview image optimization plan for a game (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "required": ["config"],
                "properties": {
                    "config": { "type": "object", "description": "PreviewOptimizeConfig payload." }
                },
                "additionalProperties": false
            }),
        ),
        // ── Wave I: Settings, Bulk Toggle, Mod Inbox Flow & Keybind Updates ──
        ro_tool(
            "get_settings",
            "Read EMMM2's non-secret application settings (theme, language, games, safety keywords, hotkeys, keyviewer, overlay, gamepad, mcp). Never exposes keyring/API keys.",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        // ── Wave J: Download History, Mod Size, Full Diagnose & AI Endpoint Check ──
        ro_tool(
            "browser_list_downloads",
            "List mod download queue and download history metadata for a game (no cookies, auth tokens, or browser history).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "get_mod_folder_size_bytes",
            "Calculate the total regular-file byte size of a single mod folder (bounded, no symlink follow).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "run_full_mod_diagnose",
            "Run a single composite diagnostic on a mod folder (metadata, size, Mod Health, duplicate/no-op resource scan, and INI components).",
            json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition {
            name: "test_ai_connection",
            description: "Verify that EMMM2's configured outbound AI endpoint is reachable without exposing any API key (requires live EMMM2 bridge).",
            safety: ToolSafety::ReadOnly,
            scope: MutationScope::None,
            annotations: ToolAnnotations {
                read_only_hint: true,
                destructive_hint: false,
                idempotent_hint: true,
                open_world_hint: true,
            },
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        // ── Wave K: Daily Snapshots & Empty Folder Scan Read-Only ──
        ro_tool(
            "list_daily_snapshots",
            "List saved daily profile/database snapshots (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ro_tool(
            "scan_empty_mod_folders",
            "Scan a game's Mods folder for empty or sidecar-only directories (requires live EMMM2 bridge).",
            json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        ),
        // ── Guarded Mutation Tools (Workspace Scope) ──
        ToolDefinition {
            name: "toggle_mod",
            description: "Enable or disable a mod folder via EMMM2's MutationCoordinator (supports dry_run=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "enable"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "enable": { "type": "boolean", "description": "true to enable, false to disable." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, validate target and return planned action without changing disk." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "apply_collection",
            description: "Apply a saved collection/loadout via EMMM2's live bridge with diffing and watcher suppression.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_safe_mode",
            description: "Enable or disable runtime Safe Mode for a game via EMMM2's live bridge.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["enabled"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "enabled": { "type": "boolean", "description": "true to enable Safe Mode, false to restore." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_mod_metadata",
            description: "Update a mod's info.json metadata (author, description, version, tags, url) atomically via EMMM2's live bridge.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "author": { "type": "string" },
                    "description": { "type": "string" },
                    "version": { "type": "string" },
                    "url": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "create_manual_checkpoint",
            description: "Create a manual rollback checkpoint for a game before performing batch changes.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["label"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "label": { "type": "string", "description": "Human-readable checkpoint label (e.g. 'MCP: before outfit cleanup')." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_theme",
            description: "Switch EMMM2's active theme to a built-in ID (onyx, light, system) or an installed custom theme ID.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["theme_id"],
                "properties": {
                    "theme_id": { "type": "string", "description": "Built-in theme ID (onyx, light, system) or custom theme ID from list_themes." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "import_theme_json",
            description: "Validate and import a custom EMMM2 theme from raw JSON (max 64 KiB) and optionally apply it immediately (supports dry_run=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["theme_json"],
                "properties": {
                    "theme_json": { "type": "string", "description": "Full custom theme JSON matching EMMM2's CustomTheme schema (id, label, config)." },
                    "apply": { "type": "boolean", "default": true, "description": "If true, switch active theme to the imported theme immediately." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, validate JSON and CSS rules without saving or switching themes." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "create_collection",
            description: "Create a new collection snapshot from the current game state or by cloning an existing collection.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "name": { "type": "string", "description": "Name for the new collection." },
                    "source_collection_id": { "type": "string", "description": "Optional collection ID to clone instead of capturing current live state." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "save_collection_changes",
            description: "Save current live mod enable/disable state back into an existing collection.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID to update." },
                    "confirm_remove_missing": { "type": "boolean", "default": false, "description": "Set true to confirm removing missing mod references." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "undo_action",
            description: "Undo a previously recorded action history entry via EMMM2's live bridge.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["history_id"],
                "properties": {
                    "history_id": { "type": "string", "description": "History entry ID from list_action_history." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "toggle_mod_safe",
            description: "Mark a mod folder as safe or unsafe via EMMM2's safety command (respects active Safe Mode guards).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "safe"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "safe": { "type": "boolean", "description": "true to mark safe, false to mark unsafe." }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave E: Move Folder, Objects CRUD, Collection Editing, History & Checkpoints ──
        ToolDefinition {
            name: "move_mods_to_object",
            description: "Move one or more mod folders into a target catalog object via EMMM2's MutationCoordinator.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_paths", "target_object_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_paths": { "type": "array", "items": { "type": "string" }, "description": "Mod folder paths relative to the game's Mods root." },
                    "target_object_id": { "type": "string", "description": "Destination object ID from list_objects." },
                    "target_subpath": { "type": "string", "description": "Optional destination subfolder inside the target object." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "create_object",
            description: "Create a new catalog object (character/weapon/category folder) for a game.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["name", "object_type"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "name": { "type": "string", "description": "Object display name." },
                    "object_type": { "type": "string", "description": "Object category (e.g. Character, Weapon, UI)." },
                    "folder_path": { "type": "string", "description": "Optional folder path relative to Mods root." },
                    "sub_category": { "type": "string", "description": "Optional sub-category label." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_object",
            description: "Rename or update an existing catalog object's name, type, or sub-category.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["object_id"],
                "properties": {
                    "object_id": { "type": "string", "description": "Object ID from list_objects." },
                    "name": { "type": "string" },
                    "object_type": { "type": "string" },
                    "sub_category": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "delete_object",
            description: "Delete a catalog object (moves folder to OS Recycle Bin; requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["object_id"],
                "properties": {
                    "object_id": { "type": "string", "description": "Object ID from list_objects." },
                    "force": { "type": "boolean", "default": false, "description": "Delete even if mods exist inside." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to execute deletion." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "pin_object",
            description: "Pin or unpin a catalog object in the sidebar.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["object_id", "pin"],
                "properties": {
                    "object_id": { "type": "string", "description": "Object ID from list_objects." },
                    "pin": { "type": "boolean", "description": "true to pin, false to unpin." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_collection",
            description: "Rename or update a saved collection's metadata settings.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." },
                    "name": { "type": "string" },
                    "sync_ini_preferences": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "delete_collection",
            description: "Delete a saved collection (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to delete the collection." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_collection_locked",
            description: "Lock or unlock a collection to protect it from accidental edits.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id", "is_locked"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." },
                    "is_locked": { "type": "boolean", "description": "true to lock, false to unlock." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "replace_collection_mod_member",
            description: "Replace a mod entry inside a saved collection with another mod.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["collection_id", "old_mod_path", "new_mod_id"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "collection_id": { "type": "string", "description": "Collection ID from list_collections." },
                    "old_mod_path": { "type": "string", "description": "Existing mod path in the collection." },
                    "new_mod_id": { "type": "string", "description": "Replacement mod ID from list_mods." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "restore_collection_revision",
            description: "Restore a collection to a previous saved revision snapshot (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["revision_id"],
                "properties": {
                    "revision_id": { "type": "string", "description": "Collection revision ID." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to restore the revision." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "redo_action",
            description: "Redo a previously undone action history entry via EMMM2's live bridge.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["history_id"],
                "properties": {
                    "history_id": { "type": "string", "description": "History entry ID from list_action_history." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "restore_checkpoint",
            description: "Restore a saved rollback checkpoint for a game (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["checkpoint_id"],
                "properties": {
                    "checkpoint_id": { "type": "string", "description": "Checkpoint ID from list_action_checkpoints." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to restore the checkpoint." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "delete_checkpoint",
            description: "Delete a saved rollback checkpoint (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["checkpoint_id"],
                "properties": {
                    "checkpoint_id": { "type": "string", "description": "Checkpoint ID from list_action_checkpoints." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to delete the checkpoint." }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave F: Storage Actions ──
        ToolDefinition {
            name: "dup_hardlink_internal_asset",
            description: "Deduplicate identical internal mod assets using NTFS hardlinks (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["keeper_path", "duplicate_paths"],
                "properties": {
                    "game_id": { "type": "string" },
                    "keeper_path": { "type": "string" },
                    "duplicate_paths": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "cold_storage_compress_mods",
            description: "Compress idle DISABLED mods into cold storage archives (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_ids"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_ids": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "cold_storage_restore_mod",
            description: "Restore a compressed mod from cold storage back to the Mods folder.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "enable_after": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "dup_resolve_batch",
            description: "Resolve cross-mod duplicate groups in a durable batch (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["requests"],
                "properties": {
                    "game_id": { "type": "string" },
                    "requests": { "type": "array", "items": { "type": "object" }, "description": "Array of ResolutionRequest payloads." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave F: Advanced Library Tooling ──
        ToolDefinition {
            name: "rename_mod_folder",
            description: "Rename a mod folder on disk while preserving DISABLED prefix semantics.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "new_name"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "new_name": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "execute_mod_merge",
            description: "Merge multiple mod folders into one cycled mod (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["source_folders", "output_name", "cycle_key"],
                "properties": {
                    "game_id": { "type": "string" },
                    "source_folders": { "type": "array", "items": { "type": "string" } },
                    "output_name": { "type": "string" },
                    "cycle_key": { "type": "string" },
                    "disable_sources": { "type": "boolean", "default": true },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "apply_auto_variant",
            description: "Apply auto-variant toggle rules to a mod folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "rules"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "rules": { "type": "array", "items": { "type": "object" } },
                    "allow_missing_libraries": { "type": "boolean", "default": false },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "glossy_skin_apply",
            description: "Apply glossy skin material adjustments to selected mod textures (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_path", "target_rel_paths", "params"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" },
                    "target_rel_paths": { "type": "array", "items": { "type": "string" } },
                    "params": { "type": "object" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "body_shape_apply",
            description: "Apply body shape deformation adjustments to selected mod meshes (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_path", "target_rel_paths", "params"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" },
                    "target_rel_paths": { "type": "array", "items": { "type": "string" } },
                    "params": { "type": "object" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "texture_tools_execute_batch",
            description: "Execute a batch texture resize/compression plan (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["target_path", "entries", "options"],
                "properties": {
                    "game_id": { "type": "string" },
                    "target_path": { "type": "string" },
                    "entries": { "type": "array", "items": { "type": "object" } },
                    "options": { "type": "object" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "install_mod_shaderfixes",
            description: "Install a mod's bundled ShaderFixes into the game importer folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_id", "mod_folder"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "mod_folder": { "type": "string" },
                    "allow_overwrite_conflicts": { "type": "boolean", "default": false },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "uninstall_mod_shaderfixes",
            description: "Uninstall tracked ShaderFixes belonging to a mod (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "bisect_start",
            description: "Start a binary-search bisect session to isolate a broken mod or INI.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["request"],
                "properties": {
                    "game_id": { "type": "string" },
                    "request": { "type": "object", "description": "StartBisectRequest payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "bisect_submit_verdict",
            description: "Submit whether the current bisect step fixed the issue.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["session_id", "expected_version", "fixed"],
                "properties": {
                    "game_id": { "type": "string" },
                    "session_id": { "type": "string" },
                    "expected_version": { "type": "integer", "minimum": 0 },
                    "fixed": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "bisect_finalize",
            description: "Finalize a bisect session and optionally keep the culprit disabled (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["session_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "session_id": { "type": "string" },
                    "keep_culprit_disabled": { "type": "boolean", "default": true },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "execute_modpack_export",
            description: "Execute a clean modpack export archive (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["request"],
                "properties": {
                    "game_id": { "type": "string" },
                    "request": { "type": "object", "description": "ModpackExportRequest payload." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave F: Discover & Import Batch Actions ──
        ToolDefinition {
            name: "discover_link_local_mod",
            description: "Link a local mod folder to a GameBanana item URL or ID.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["url_or_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "url_or_id": { "type": "string" },
                    "file_id": { "type": "number" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "discover_unlink_local_mod",
            description: "Unlink a local mod from its tracked GameBanana item (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "discover_restore_mod_backup",
            description: "Restore a mod from a saved Discover update backup (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["backup_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "backup_id": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "analyze_import_batch",
            description: "Analyze a pending import batch (extract & match candidates).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "game_id": { "type": "string" },
                    "input": { "type": "object", "description": "AnalyzeImportBatchOptions payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "commit_import_batch",
            description: "Commit a reviewed import batch into the Mods folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "game_id": { "type": "string" },
                    "input": { "type": "object", "description": "CommitImportBatchInput payload." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave G: Automation, KeyViewer, Overlay & Reload Mutations ──
        ToolDefinition {
            name: "save_hotkey_configuration",
            description: "Save global hotkeys and KeyViewer configuration with optimistic revision check (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["expected_revision", "hotkeys", "keyviewer"],
                "properties": {
                    "expected_revision": { "type": "integer", "minimum": 0 },
                    "hotkeys": { "type": "object" },
                    "keyviewer": { "type": "object" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "toggle_ingame_overlay",
            description: "Toggle visibility of the in-game overlay window.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "hide_ingame_overlay",
            description: "Hide the in-game overlay window.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "save_overlay_bounds",
            description: "Update the in-game overlay window position and dimensions.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["width", "height", "x", "y"],
                "properties": {
                    "width": { "type": "integer", "minimum": 100 },
                    "height": { "type": "integer", "minimum": 100 },
                    "x": { "type": "integer" },
                    "y": { "type": "integer" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "reset_overlay_position",
            description: "Reset the in-game overlay window position to default.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_overlay_layout_mode",
            description: "Change the in-game overlay layout mode (e.g. compact, expanded).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": { "type": "string", "description": "OverlayLayoutMode enum value." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "dismiss_pending_game_reload",
            description: "Dismiss the pending reload reminder banner for a game.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": { "game_id": { "type": "string" } },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "reload_game_config_confirmed",
            description: "Trigger a confirmed 3DMigoto config reload (sends reload key only if game is focused; requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave H: 3D Snapshots, Thumbnails, Crop & Gallery Mutations ──
        ToolDefinition {
            name: "save_mod_3d_snapshot",
            description: "Save a captured 3D viewer snapshot (base64 PNG/WebP) into EMMM2's snapshot cache for a mod.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "fingerprint", "preset_id", "image_base64"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "fingerprint": { "type": "string" },
                    "preset_id": { "type": "string" },
                    "image_base64": { "type": "string", "description": "Base64-encoded PNG/WebP snapshot payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "paste_thumbnail",
            description: "Set a mod's primary thumbnail from base64-encoded image bytes (e.g. from a 3D snapshot or custom AI-generated image).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "image_base64"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "image_base64": { "type": "string", "description": "Base64-encoded image bytes (PNG/JPEG/WebP)." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_mod_thumbnail",
            description: "Set a mod's primary thumbnail from an existing local image file path (e.g. cached 3D snapshot).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "source_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "source_path": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "save_mod_preview_image",
            description: "Save a custom image (base64, e.g. AI-generated cover) into a mod's preview gallery.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "object_name", "image_base64"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "object_name": { "type": "string" },
                    "image_base64": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "import_mod_preview_from_url",
            description: "Download and save a mod preview/thumbnail from an HTTPS URL (e.g. GameBanana) via EMMM2's SSRF-guarded downloader.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations {
                read_only_hint: false,
                destructive_hint: false,
                idempotent_hint: false,
                open_world_hint: true,
            },
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "object_name", "image_url"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "object_name": { "type": "string" },
                    "image_url": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_mod_thumbnail_crop",
            description: "Non-destructively set or clear the focal crop/zoom framing (x, y in 0..1, scale in 1..4) in a mod's info.json.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "x": { "type": "number", "minimum": 0, "maximum": 1 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1 },
                    "scale": { "type": "number", "minimum": 1, "maximum": 4 },
                    "clear": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_mod_preview_image_hidden",
            description: "Hide or show a specific preview image in a mod's gallery to keep thumbnails tidy (non-destructive).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "image_path", "hidden"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "image_path": { "type": "string" },
                    "hidden": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "remove_mod_preview_image",
            description: "Remove a preview image from a mod's gallery (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "image_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "image_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        // ── Wave I: Bulk Toggle, Mod Inbox Batch Flow & Settings Mutations ──
        ToolDefinition {
            name: "bulk_toggle_mods",
            description: "Enable or disable multiple mod folders in a single atomic batch (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["paths", "enable"],
                "properties": {
                    "game_id": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Mod folder paths relative to the game's Mods root." },
                    "enable": { "type": "boolean" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "create_mod_inbox_batch",
            description: "Create an import batch directly from archives/folders in the game's Mod Inbox.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "game_id": { "type": "string" },
                    "input": { "type": "object", "description": "CreateModInboxBatchInput payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_import_item_classification",
            description: "Set the target object/category classification for an import batch item before commit.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "input": { "type": "object", "description": "SetImportItemClassificationInput payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_import_item_decision",
            description: "Set Proceed/Skip decision for a single item inside an import batch.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "input": { "type": "object", "description": "SetImportItemDecisionInput payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_import_batch_decisions",
            description: "Set Proceed/Skip decisions for multiple items inside an import batch.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["input"],
                "properties": {
                    "input": { "type": "object", "description": "SetImportBatchDecisionsInput payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_language",
            description: "Change EMMM2's UI language (e.g. 'en', 'id', 'zh', 'ja', 'ko').",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["language"],
                "properties": {
                    "language": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "set_display_comfort",
            description: "Update EMMM2's display comfort settings (ui_scale, glass_blur_intensity, reduce_motion_override).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["comfort"],
                "properties": {
                    "comfort": { "type": "object", "description": "DisplayComfortConfig payload." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "save_overlay_gamepad_config",
            description: "Save in-game overlay and gamepad shortcut configuration with optimistic revision check (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["expected_revision", "overlay", "gamepad"],
                "properties": {
                    "expected_revision": { "type": "number" },
                    "overlay": { "type": "object" },
                    "gamepad": { "type": "object" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "preview_optimize_run",
            description: "Run preview image optimization for a game (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["config"],
                "properties": {
                    "config": { "type": "object", "description": "PreviewOptimizeConfig payload." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "preview_optimize_cancel",
            description: "Cancel an in-progress preview image optimization run.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        // ── Wave K: Daily Snapshots, Tooling Reverts, Reconcile & Maintenance ──
        ToolDefinition {
            name: "capture_daily_snapshot_now",
            description: "Capture a daily profile/database snapshot immediately.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "restore_daily_snapshot",
            description: "Restore a saved daily profile/database snapshot by filename (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["filename"],
                "properties": {
                    "filename": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "rollback_mod_merge",
            description: "Rollback a previously merged mod folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["merged_folder"],
                "properties": {
                    "game_id": { "type": "string" },
                    "merged_folder": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "remove_auto_variant",
            description: "Remove applied auto-variant rules from a mod folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "glossy_skin_revert",
            description: "Revert glossy skin material changes using saved backups (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "body_shape_revert",
            description: "Revert body shape mesh deformations using saved backups (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["mod_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "mod_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "texture_tools_restore_backups",
            description: "Restore original textures from texture-tools backups in a mod folder (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["target_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "target_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "reconcile_disk_state",
            description: "Trigger disk-to-database state reconciliation for a game.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "game_id": { "type": "string" },
                    "force_full": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "run_maintenance",
            description: "Run routine cache/database maintenance pruning.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "clear_old_thumbnails",
            description: "Clear expired cached thumbnails past retention window (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "properties": {
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "clean_empty_mod_folders",
            description: "Move confirmed empty/sidecar-only mod folders to the OS Recycle Bin (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::DESTRUCTIVE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["paths"],
                "properties": {
                    "game_id": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "ignore_object_conflict",
            description: "Ignore a known object conflict pair for specified mods.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["object_id", "mod_ids"],
                "properties": {
                    "game_id": { "type": "string" },
                    "object_id": { "type": "string" },
                    "mod_ids": { "type": "array", "items": { "type": "string" } }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "revoke_object_conflict",
            description: "Revoke an ignored object conflict rule so warnings reappear.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::Workspace,
            annotations: ToolAnnotations::WORKSPACE_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["object_id"],
                "properties": {
                    "game_id": { "type": "string" },
                    "object_id": { "type": "string" }
                },
                "additionalProperties": false
            }),
        },
        // ── Guarded Mutation Tools (INI Cleanup Scope) ──
        ToolDefinition {
            name: "prune_noop_switches",
            description: "Remove empty or no-op [Key*] sections from a mod's INI files (writes .ini.noop-bak backups; supports dry_run=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, scan and report no-op sections without writing files." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "write_mod_ini",
            description: "Overwrite an existing .ini file inside a mod folder with strict guardrails: canonical containment, <= 256 KiB, no NUL bytes, automatic .ini.mcp-bak backup, and requires dry_run=true OR confirm=true.",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::DESTRUCTIVE_INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "ini_path", "content"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "ini_path": { "type": "string", "description": "Relative path of the .ini file inside the mod folder." },
                    "content": { "type": "string", "description": "Full updated INI text content (max 256 KiB)." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, validate and report byte/line delta without writing disk." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to actually write the file (after reviewing dry_run output)." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "apply_safe_ini_repair",
            description: "Apply safe 3DMigoto flow-control repairs to a mod .ini file (automatic backup; requires dry_run=true OR confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["relative_ini_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "relative_ini_path": { "type": "string", "description": "Path to the .ini file relative to the game's Mods root." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, preview repairs without modifying disk." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to apply repairs on disk." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "apply_multi_ini_merge",
            description: "Merge multiple active .ini files inside a mod folder into one combined INI (automatic backup & invariant checks; requires dry_run=true OR confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path"],
                "properties": {
                    "game_id": { "type": "string", "description": "Game ID (defaults to active game)." },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root." },
                    "output_ini_name": { "type": "string", "description": "Optional merged INI filename." },
                    "disable_sources": { "type": "boolean", "default": true, "description": "Disable source INI files after successful merge." },
                    "dry_run": { "type": "boolean", "default": false, "description": "If true, preview the merge plan without modifying disk." },
                    "confirm": { "type": "boolean", "default": false, "description": "Must be true to execute the merge on disk." }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "rekey_cycle_var",
            description: "Safely change a mod's [Key*] cycle binding for a specific variable (works on both enabled and disabled mods; creates backup; requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "var_name", "key_input"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root (enabled or DISABLED)." },
                    "var_name": { "type": "string", "description": "Cycle variable name from analyze_mod_components." },
                    "key_input": { "type": "string", "description": "New keybinding (e.g. 'k', 'alt g', 'VK_F8')." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "apply_keybind_scope",
            description: "Update keybind slot-guard scope on an enabled or disabled mod folder (creates backup; requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["folder_path", "options"],
                "properties": {
                    "game_id": { "type": "string" },
                    "folder_path": { "type": "string", "description": "Mod folder path relative to the game's Mods root (enabled or DISABLED)." },
                    "options": { "type": "object", "description": "SlotGuardOptions payload." },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "restore_safe_ini_repair",
            description: "Restore a mod INI file from its safe-repair backup (requires confirm=true).",
            safety: ToolSafety::Mutating,
            scope: MutationScope::IniCleanup,
            annotations: ToolAnnotations::DESTRUCTIVE_INI_MUTATION,
            input_schema: json!({
                "type": "object",
                "required": ["relative_ini_path"],
                "properties": {
                    "game_id": { "type": "string" },
                    "relative_ini_path": { "type": "string" },
                    "confirm": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }),
        },
    ]
}

pub fn is_tool_allowed(
    tool: &ToolDefinition,
    allow_workspace_mutations: bool,
    allow_ini_mutations: bool,
) -> bool {
    match tool.scope {
        MutationScope::None => true,
        MutationScope::Workspace => allow_workspace_mutations,
        MutationScope::IniCleanup => allow_ini_mutations,
    }
}

pub fn visible_tools(
    allow_workspace_mutations: bool,
    allow_ini_mutations: bool,
) -> Vec<ToolDefinition> {
    all_tools()
        .into_iter()
        .filter(|tool| is_tool_allowed(tool, allow_workspace_mutations, allow_ini_mutations))
        .collect()
}

pub fn tool_summaries(
    allow_workspace_mutations: bool,
    allow_ini_mutations: bool,
) -> Vec<McpToolSummaryDto> {
    all_tools()
        .into_iter()
        .map(|tool| McpToolSummaryDto {
            enabled: is_tool_allowed(&tool, allow_workspace_mutations, allow_ini_mutations),
            name: tool.name.to_string(),
            description: tool.description.to_string(),
            safety: tool.safety,
            scope: tool.scope,
        })
        .collect()
}

pub fn find_tool(name: &str) -> Option<ToolDefinition> {
    all_tools().into_iter().find(|t| t.name == name)
}

pub fn static_resources() -> Vec<ResourceDefinition> {
    vec![ResourceDefinition {
        uri: "emmm://games",
        name: "Configured Games",
        description: "List of configured 3DMigoto games, active game ID, and Safe Mode status.",
        mime_type: "application/json",
    }]
}

pub fn resource_templates() -> Vec<ResourceDefinition> {
    vec![
        ResourceDefinition {
            uri: "emmm://game/{game_id}/mods",
            name: "Game Mods",
            description: "Paginated index of mods for a specific game.",
            mime_type: "application/json",
        },
        ResourceDefinition {
            uri: "emmm://game/{game_id}/objects",
            name: "Game Catalog Objects",
            description: "Catalog objects (characters, weapons, UI) and mod counts for a game.",
            mime_type: "application/json",
        },
        ResourceDefinition {
            uri: "emmm://game/{game_id}/keybindings",
            name: "Active In-Game Keybindings",
            description: "Active keybindings and toggles across currently enabled mods.",
            mime_type: "application/json",
        },
        ResourceDefinition {
            uri: "emmm://game/{game_id}/collections",
            name: "Game Collections",
            description: "Saved collections/loadouts for a specific game.",
            mime_type: "application/json",
        },
        ResourceDefinition {
            uri: "emmm://game/{game_id}/conflicts",
            name: "Game Active Conflicts",
            description: "Active hash/resource conflicts for a specific game.",
            mime_type: "application/json",
        },
        ResourceDefinition {
            uri: "emmm://game/{game_id}/history",
            name: "Game Action History",
            description: "Recent action history entries for a specific game.",
            mime_type: "application/json",
        },
    ]
}

pub fn prompts() -> Vec<PromptDefinition> {
    vec![
        PromptDefinition {
            name: "diagnose-mod-conflict",
            description: "Investigate why a character or weapon glitches in-game by scanning active hash conflicts and mod health.",
            arguments: vec![
                PromptArgument {
                    name: "game_id",
                    description: "Optional game ID (defaults to active game).",
                    required: false,
                },
                PromptArgument {
                    name: "character_or_mod",
                    description: "Character name or mod folder to focus on.",
                    required: false,
                },
            ],
        },
        PromptDefinition {
            name: "cleanup-unused-switches",
            description: "Audit a mod folder for duplicate resources and no-op [Key*] INI switches, then propose safe cleanup.",
            arguments: vec![PromptArgument {
                name: "folder_path",
                description: "Target mod folder path relative to the game's Mods root.",
                required: true,
            }],
        },
        PromptDefinition {
            name: "organize-loadout",
            description: "Review currently enabled mods and collections to suggest a clean, conflict-free loadout.",
            arguments: vec![PromptArgument {
                name: "game_id",
                description: "Optional game ID (defaults to active game).",
                required: false,
            }],
        },
        PromptDefinition {
            name: "find-keybind",
            description: "Find all active in-game hotkeys and toggles for a specific character or mod.",
            arguments: vec![
                PromptArgument {
                    name: "query",
                    description: "Character, weapon, or mod name to search for.",
                    required: true,
                },
                PromptArgument {
                    name: "game_id",
                    description: "Optional game ID (defaults to active game).",
                    required: false,
                },
            ],
        },
        PromptDefinition {
            name: "audit-game-health",
            description: "Run a full diagnostic sweep (conflicts, broken refs, heavy mods, and outdated mods) for a game.",
            arguments: vec![PromptArgument {
                name: "game_id",
                description: "Optional game ID (defaults to active game).",
                required: false,
            }],
        },
        PromptDefinition {
            name: "reclaim-disk-space",
            description: "Analyze disk usage, heavy mods, and junk/orphan files to propose safe storage cleanup.",
            arguments: vec![PromptArgument {
                name: "game_id",
                description: "Optional game ID (defaults to active game).",
                required: false,
            }],
        },
    ]
}
