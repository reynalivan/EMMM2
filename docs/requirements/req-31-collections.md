# Epic 31: Virtual Collections (Loadouts)

> **[2026-12-20] History & Revisions note:** Collection updates, member replacements, deletes, and pre-apply snapshots now record immutable entries in `collection_revisions` (surfaced in History & Backups -> Preset Revisions). Restoring a revision enforces the `is_locked` guard: locked collections must be unlocked before restoring.
>
> **[2026-12-14] Architecture note:** The legacy `disabled_reason`, `is_unsaved`, `last_active`, and `is_safe_context` columns have been REMOVED. Enabled/disabled status derives from the disk `DISABLED ` prefix via Disk Reconcile; runtime baseline/draft state lives in `collection_runtime_state` (`active_collection_id`, `draft_collection_id`, `draft_base_collection_id`); Safe Mode filtering is applied dynamically at apply/preview time (`safe_mode_enabled`, `effective_target_tree_nodes`, `is_safe` + `safety_source`).

## 1. Executive Summary

- **Problem Statement**: Users frequently switch gameplay contexts (e.g., streaming, full-overhaul, vanilla), making manual toggling of dozens of mods error-prone. Restoring exact loadouts requires a system capable of atomic mass activation, conflict resolution, graceful failure handling, and self-healing when folders are moved.
- **Proposed Solution**: Virtual Collections built on `collections`, `collection_mods`, `collection_objects`, and `collection_runtime_state`. The system features an **Exclusive Swap**, **Runtime Drift & `Last changes` Draft Tracking** (capturing a single restore draft in `collection_runtime_state.draft_collection_id` before applying another preset and clearing it on `restore_last_changes` / `clear_last_changes`), **Pre-Apply Path & Traversal Validation** (preventing ghost applies or writes outside `mods_path`), **Cross-Collection Auto-Healing** (case-insensitive object/mod path rewrites with conflict deduplication), **preview-tree metadata persistence** (`preview_path`, `node_type`, `warnings_json`), and **Task Recovery** (`recovery:required` events) to resume interrupted operations. Filesystem toggles for collection apply, safe/unsafe switch, and manual runtime toggle share the same runtime mutation engine.
- **Success Criteria**:
  - `apply_collection` exclusively enables target mods (filtering out Safe-Mode-ineligible entries when runtime Safe Mode is enabled) and disables the rest cleanly.
  - Pre-Apply Validation verifies relative path boundaries and disk existence BEFORE mutating `Last changes` draft state or writing filesystem renames; `ignore_missing = false` returns `CollectionError::MissingMods` while leaving any existing draft untouched.
  - Moving or renaming objects/mods cascades path updates across saved collections case-insensitively and removes stale conflicting `(collection_id, path_key)` rows safely.
  - Interrupted `apply_collection` / Safe Mode transitions leave `PENDING` rows in `tasks` and trigger `recovery:required` recovery prompts on startup or failure.

---

## 2. User Experience & Functionality

### User Stories

#### US-31.1: Context-Sensitive Creation & Save As

As a user, I want to save my currently active mods as a permanent collection, so that I can easily revert to this exact setup later.

| ID        | Type        | Criteria                                                                                                                                                                                                                                                                  |
| --------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-31.1.1 | ✅ Positive | Given the active state is an Unsaved Collection, when I click "Save Collection", the system prompts for a name and performs a "Save As" operation — creating a new permanent collection and deleting the old Unsaved record.                                              |
| AC-31.1.2 | ✅ Positive | Given the Save operation is triggered, the backend validates all active mods against the physical disk; if a mod has 0 active items, the save is rejected with a "Cannot save an empty collection" error.                                                                 |
| AC-31.1.3 | ✅ Positive | Given a created Collection, the current Safe Mode state determines its `is_safe_context`. If created in Safe Mode, it is hidden entirely when the app is in Unsafe Mode, ensuring zero cross-corridor leakage.                                                            |
| AC-31.1.4 | ❌ Negative | Given I click Save but a physical folder for an active mod has just been deleted externally by the user, the saved collection keeps a logical missing reference and marks it as missing in preview/apply state until the user explicitly updates the original collection. |

---

#### US-31.2: Pre-Apply Validation & Exclusive Swap

As a user, I want to activate a preset and have the app automatically disable all other mods, while warning me if any saved mods have gone missing from my disk.

| ID        | Type        | Criteria                                                                                                                                                                                                                                                                                         |
| --------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| AC-31.2.1 | ✅ Positive | Given a collection is clicked, the system runs a Pre-Apply Validation. If all physical mod paths exist, the system proceeds to the Exclusive Swap automatically.                                                                                                                                 |
| AC-31.2.2 | ❌ Negative | Given some mods in the collection are physically missing from the disk and `ignore_missing = false`, the backend returns a `MissingModsError` array before any rename. The React UI intercepts this and displays a "Missing Mods" dialog listing the lost paths.                                 |
| AC-31.2.3 | ✅ Positive | Given the Missing Mods dialog, if the user clicks "Skip & Apply", the frontend re-triggers the apply command with `ignore_missing = true`, skipping the lost mods, returning skip warnings, and proceeding with the swap.                                                                        |
| AC-31.2.4 | ✅ Positive | Given the swap executes, it acquires an `OperationLock`, suppresses the Watcher, and delegates the enabled/disabled filesystem renames to the shared runtime mutation engine (rename-only), then converges the DB via an inline scoped Disk Reconcile held under the per-game orchestrator lock. |
| AC-31.2.5 | ⚠️ Edge     | Given the collection contains multiple active mods for the same Object (e.g., two skins for Albedo), the automated apply ignores/bypasses standard duplicate hash warnings and applies them simultaneously.                                                                                      |

---

#### US-31.3: Dirty State & Topbar Synchronization

As a user, I want the system to recognize when I manually modify an active preset, so that my changes are tracked and my Topbar reflects the "Unsaved" status.

| ID        | Type        | Criteria                                                                                                                                                                                                                                                                |
| --------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-31.3.1 | ✅ Positive | Given a saved Collection is active, when I toggle a mod manually OR Disk Reconcile detects an external rename/move/INI/info change, the state becomes "Dirty".                                                                                                          |
| AC-31.3.2 | ✅ Positive | Given a Dirty event, the backend automatically upserts ONE `is_unsaved = true` collection for the current corridor, snapshots the currently enabled mods into it, and keeps any internal timestamp/raw DB name implementation detail hidden from the user-facing label. |
| AC-31.3.3 | ✅ Positive | Given the Unsaved Collection is created, Collection List, Topbar trigger, Topbar dropdown/context panel, Collection Preview, and switcher dialog all render the same canonical display name for that corridor-scoped unsaved state.                                     |
| AC-31.3.4 | ⚠️ Edge     | Given the user manually switches back to the original saved Collection via the Topbar, the system applies it, overriding the Unsaved changes, and updates the Topbar to the clean state.                                                                                |
| AC-31.3.5 | ✅ Positive | Given the active collection is shown in the Topbar dropdown, clicking that same active collection does NOT open an Apply dialog and does NOT trigger a self-apply operation.                                                                                            |
| AC-31.3.6 | ✅ Positive | Given the active corridor state is unsaved, the canonical user-facing labels are corridor-aware: `Unsaved SAFE Preset` for the Safe corridor and `Unsaved UNSAFE Preset` for the Unsafe corridor.                                                                       |

---

#### US-31.4: Cross-Collection Auto-Healing

As a user, I want my saved collections to remain intact even if I move a mod folder to a different Object category or rename it.

| ID        | Type        | Criteria                                                                                                                                                                                                    |
| --------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-31.4.1 | ✅ Positive | Given a user moves a mod via the "Move to Object" dialog, the backend collection auto-healing service runs inside the mutation boundary.                                                                    |
| AC-31.4.2 | ✅ Positive | Given auto-healing runs, the system updates `mod_path` and `object_id` for that specific `mod_id` across ALL saved collections in the database.                                                             |
| AC-31.4.3 | ✅ Positive | Given the path cascades successfully, the user can apply a collection from 3 months ago and it will correctly activate the mod in its newly moved location without triggering a Pre-Apply Validation error. |

---

#### US-31.5: Task Recovery (Crash Resiliency)

As a system, I want to track mass I/O operations, so that if the app is killed forcefully, it can recover safely on the next boot.

| ID        | Type        | Criteria                                                                                                                                                                                                                 |
| --------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| AC-31.5.1 | ✅ Positive | Given `apply_collection` or `switch_mode` starts, it writes a `PENDING` record to the `tasks` DB table containing the operation payload.                                                                                 |
| AC-31.5.2 | ✅ Positive | Given the operation finishes successfully, the `tasks` record is marked `COMPLETED`.                                                                                                                                     |
| AC-31.5.3 | ❌ Negative | Given the app is force-closed during the rename loop, the `tasks` record remains `PENDING`. On next boot, the backend emits `RECOVERY_REQUIRED` to the frontend.                                                         |
| AC-31.5.4 | ✅ Positive | Given the `RECOVERY_REQUIRED` event, the UI blocks the grid and shows a Dialog: "An operation was interrupted. Resume or Abort?", allowing the backend to re-run the Pre-Apply Validation and finish the remaining loop. |

---

#### US-31.6: Active Collection Deletion

As a user, I want to delete a preset I no longer need without it altering the physical mods that are currently active in my game.

| ID        | Type        | Criteria                                                                                                                                                                                                                                     |
| --------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-31.6.1 | ✅ Positive | Given the user deletes a Collection that is currently NOT active, the DB record is deleted and nothing else changes.                                                                                                                         |
| AC-31.6.2 | ✅ Positive | Given the user deletes the currently active Collection, the physical disk is NOT altered (no mods are disabled).                                                                                                                             |
| AC-31.6.3 | ✅ Positive | Given the active collection is deleted, the backend immediately snapshots the current active disk state into a new corridor-scoped Unsaved collection and sets it as active in the same request, avoiding any transient `NULL` active state. |

---

#### US-31.7: Preview TreeView Semantics & Counting

As a user, I want collection previews to reflect the real active hierarchy of my folders, so that I can understand which active mods will resolve, which branches are blocked by disabled parents, and how many active mods the preset effectively contains.

| ID        | Type        | Criteria                                                                                                                                                                                                                                                                                                                                |
| --------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-31.7.1 | ✅ Positive | Given a collection preview is rendered, Object folders appear as the root level in the treeview, and any relevant `ContainerFolder` ancestors are rendered in full depth so the user can understand the hierarchy.                                                                                                                      |
| AC-31.7.2 | ✅ Positive | Given an active snapshot path resolves to a `VariantContainer`, the preview renders only the main `VariantContainer` row and stops there; child variant folders or leaf mods under that container are not shown in the tree.                                                                                                            |
| AC-31.7.3 | ✅ Positive | Given an active snapshot path resolves to a `ModPackRoot`, the preview renders only the main mod-pack folder row; internal asset subfolders are not shown in the tree.                                                                                                                                                                  |
| AC-31.7.4 | ✅ Positive | Given an active snapshot path resolves to a `FlatModRoot`, the preview renders a terminal leaf using the flat mod file/folder name only, without expanding artificial subfolder noise below the Object root.                                                                                                                            |
| AC-31.7.5 | ✅ Positive | Given an enabled child mod exists under a disabled ancestor `ContainerFolder`, that branch is moved into a dedicated bottom section (for non-impactful/inactive-container branches), the first disabling parent shows a disabled-state chip + warning tooltip, and enabled descendants show `Disabled by Container`.                    |
| AC-31.7.6 | ✅ Positive | Given a terminal preview node is corrupt (for example a `VariantContainer` with a 0 KB root `.ini`), the preview renders a single terminal node only once, preserves its terminal type chip, and shows a warning icon/tooltip instead of duplicating subfolders or sibling rows.                                                        |
| AC-31.7.7 | ✅ Positive | Given a collection contains nested `ContainerFolder` chains, `VariantContainer` roots, and `ModPackRoot` roots, the displayed mod count uses preview-tree semantics: terminal `Mod` leaves count as 1, visible `VariantContainer` rows count as 1, visible `ModPackRoot` rows count as 1, and parent `ContainerFolder` rows count as 0. |
| AC-31.7.8 | ❌ Negative | Given the raw snapshot stores multiple child rows under one `VariantContainer` or `ModPackRoot`, the list/grid/topbar must NOT display the raw snapshot row count; all collection counts must be derived from the collapsed preview tree representation.                                                                                |
| AC-31.7.9 | ✅ Positive | Given collections are saved to disk, `collection_mods` persists enough preview metadata (`preview_path`, `node_type`, `warnings_json`) so variant/mod-pack/flat preview semantics can be reconstructed without relying solely on live path reclassification.                                                                            |

---

### Non-Goals

- No multi-level Undo history (Undo is implicitly handled by re-selecting a previous collection).
- The legacy collection undo IPC is removed; `undo_collection_id` remains only as corridor state metadata for recovery and preview semantics.
- No cross-game collections (collections are strictly scoped to `game_id`).
- No writing collection names into the portable `info.json` (collections are purely DB-driven for faster I/O).
- Collection apply and corridor switch must keep `WorkspaceViewModel.explorer` and Preview aligned to the active corridor; applying a collection must never surface mods from the opposite corridor in the main runtime grid/panel.

---

## 3. Technical Specifications

### Architecture Overview

```rust
// Backend Service: Collections (apply.rs, storage.rs, recovery.rs, preview.rs)

apply_collection(game_id, collection_id, ignore_missing):
  1. Write `PENDING` / `RUNNING` record to `tasks`.
  2. Pre-Apply Validation:
     - Query `collection_mods` + validate relative path boundaries (`mods_path` containment) and physical existence BEFORE mutating `Last changes` draft state.
     - If missing && !ignore_missing -> Return `CollectionError::MissingMods { count, paths }`.
  3. Capture `Last changes` restore draft (if switching away from another active state) and persist draft intent only after pre-apply path checks pass.
  4. Acquire `OperationLock(game_id)` & Suppress Watcher.
  5. Exclusive Diff Calculation:
     - `to_enable`: Targets currently disabled and eligible under active `safe_mode_enabled` policy (`is_safe` + `safety_source`).
     - `to_disable`: Non-targets currently enabled.
  6. Runtime Mutation Engine:
     - Resolve targets by `mod_id` or canonical `folder_path_key`.
     - Preflight missing paths, path traversal, target collisions, and no-op plans before renaming.
     - Apply/strip `"DISABLED "` for target mod folders and converge DB projection via inline scoped Disk Reconcile.
  7. Finalize runtime baseline in `collection_runtime_state` (clearing consumed `draft_collection_id` / draft row when restoring `Last changes`).
  8. Mark `tasks` -> `COMPLETED` (on crash/interruption, emit `recovery:required`).
  9. Return `ApplyResult`.

dirty-state snapshot & `Last changes` service:
  1. Runtime drift (`collection_runtime_state`) tracks active baseline (`active_collection_id`), `runtime_status` (`clean` | `modified` | `unsaved`), and optional `Last changes` draft (`draft_collection_id`).
  2. `save_collection_changes` updates the baseline collection snapshot; `restore_last_changes` applies and consumes the draft; `clear_last_changes` discards the draft.

build_collection_preview_tree(objects, mods, mods_path):
  1. Group snapshot rows by Object and use `CollectionObject.path_key` as the folder anchor.
  2. Resolve each member to a terminal preview target using stored metadata first (`preview_path`, `node_type`, `warnings_json`), then fall back to Epic 11 classification only when metadata is absent.
  3. Preserve full `ContainerFolder` chains in the rendered tree.
  4. Collapse terminal display rules:
     - `FlatModRoot` -> terminal leaf
     - `ModPackRoot` -> terminal folder row only
     - `VariantContainer` -> terminal folder row only
  5. If any ancestor `ContainerFolder` is disabled, route that branch into a dedicated bottom section for inactive/non-impactful container branches.
  6. Attach warning tooltip metadata (for example corrupt 0 KB `.ini`) directly to the terminal preview node.
  7. Derive display counts from the preview tree:
     - visible `Mod` leaf = 1
     - visible `VariantContainer` = 1
     - visible `ModPackRoot` = 1
     - inactive-container section rows = 0
     - `ContainerFolder` / Object rows = 0
```

### Integration Points

| Component               | Detail                                                                                                                                                                                                                                                              |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Topbar State Sync       | Commands return `active_collection_id`; React binds Topbar Dropdown value directly to `activeCollectionId` Zustand state. Active collection rows in the Topbar dropdown are non-applicable and must not open self-apply dialogs.                                    |
| Collection Display Name | Collection List, Topbar trigger, Topbar dropdown/context panel, Collection Preview, and switcher dialog must all use the same shared unsaved display-name resolver. User-facing unsaved names are corridor-aware (`Unsaved SAFE Preset` / `Unsaved UNSAFE Preset`). |
| Collection List Count   | `CollectionSummary.mod_count` MUST be derived from preview-tree semantics, not raw `collection_mods` row count, so list numbers match the preview hierarchy.                                                                                                        |
| Preview Panel Payload   | Collection preview, apply preview, and corridor switch preview MUST expose ready-to-render tree payloads rather than requiring the frontend to infer hierarchy from flat member rows.                                                                               |
| Snapshot Persistence    | `collection_mods` persists `preview_path`, `node_type`, and `warnings_json` so saved collection previews remain stable for flat/mod-pack/variant semantics and warning badges.                                                                                      |
| ObjectList Payload      | Backend queries MUST return `active_mod_paths: string[]` per Object so the UI Preview Panel correctly highlights active mods.                                                                                                                                       |
| Disk Reconcile Hook     | Disk Reconcile results map to the collection dirty-state snapshot service to immediately mark manual Explorer changes as Unsaved.                                                                                                                                   |
| Move/Rename Hook        | Backend move/rename mutations update `collection_mods.mod_path` through the collection auto-healing service.                                                                                                                                                        |

### Runtime Dirty-State Trigger Matrix

| Trigger                                                                 | Owner                               | Marks Collection Dirty         | Emits `disk_reconcile:result` |
| ----------------------------------------------------------------------- | ----------------------------------- | ------------------------------ | ----------------------------- |
| Watcher / external rename-move-add-delete-enable-disable                | Disk Reconcile                      | Yes                            | Yes                           |
| Window refocus / first Mods entry / game switch hydrate / manual repair | Disk Reconcile                      | Yes when runtime state changed | Yes                           |
| `write_mod_ini` / `update_mod_info`                                     | Disk Reconcile (`InternalMutation`) | Yes                            | Yes                           |
| Explicit toggle / bulk toggle / move from UI                            | Rename + QUIET scoped reconcile     | Yes                            | No (result drives refresh)    |
| Explicit rename / delete mod from UI                                    | Rename + scoped reconcile           | Yes                            | Yes                           |
| Explicit restore from trash                                             | Watcher + Disk Reconcile            | Yes if runtime state changed   | Yes                           |
| Thumbnail-only mutation                                                 | Disk Reconcile (`InternalMutation`) | No                             | Yes                           |

### Security & Privacy

- **Corridor Enforcement**: When runtime Safe Mode (`runtime_safe_mode_for`) is active for a game, apply and preview dynamically filter `effective_target_tree_nodes` / `effective_target_projected_state` to exclude unsafe or unclassified (`safety_source = 'unknown'`) members while reporting excluded counts clearly in `ApplyPreview` and `ApplyResult`.
- **Path & Validation Guards**: All persisted relative member paths validate strictly inside `mods_path`, preventing path-traversal writes across `validate_paths` and `batch_rename`.

---

## 4. Dependencies

- **Blocked by**: Epic 13 (Core Mod Ops - `rename_mod`), Epic 14 (OperationLock), Epic 28 (File Watcher), Epic 30 (Safe Mode - `switch_mode` uses these APIs), Epic 11 (Folder Listing & Classification semantics reused by collection preview trees).
- **Blocks**: Epic 35 (Smart Randomizer - uses collections backend to commit proposals).
