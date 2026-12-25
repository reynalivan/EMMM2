# Epic 30: Privacy & Safe Mode (Hybrid Runtime Isolation + UI View Mask)

> **[2026-12-14] Architecture note:** Safe Mode runs as a two-layer **Hybrid Runtime Isolation + UI Masking** architecture: toggling per-game runtime Safe Mode (`settings.safety.runtime_safe_mode_by_game[game_id]`) physically disables active unsafe/unclassified mods and checkpoints a restore snapshot (`safe_mode_restore`) via crash-resilient `tasks` execution (`prepare_safe_mode_transition` / `execute_safe_mode_transition`), while the frontend also masks/blurs ineligible cards and preview items (`is_safe = false` or `isHiddenByMask`). Legacy PIN gate and standalone `switch_corridor` remain removed.

## 1. Executive Summary

- **Problem Statement**: Users manage mods with varying content sensitivity. Opening the app on stream or in public risks activating or displaying NSFW/unclassified mods and thumbnails.
- **Proposed Solution**: Per-game runtime Safe Mode isolation backed by `is_safe` and `safety_source` classification plus immediate frontend privacy masking (`isHiddenByMask` / blur). Unclassified mods (`safety_source = 'unknown'` or empty/null) are treated as Safe-Mode-ineligible until explicitly classified safe (`manual`, `auto_tagged` safe, or preset rule).
- **Success Criteria**:
  - **Runtime Isolation**: Entering Safe Mode disables active unsafe/unclassified mods and persists a `safe_mode_restore` snapshot. Exiting Safe Mode restores previously disabled unsafe mods only when their owning parent Object is still enabled (`live.object_states`).
  - **Mutation & Breach Guards**: While runtime Safe Mode is enabled for a game, direct unsafe/unclassified enable toggles, `set_mod_safe(false)` / `bulk_set_safe(false)` on active mods, and unsafe/unclassified Randomizer candidates are blocked. External activation of ineligible mods triggers a `DiskReconcileWarningKind::SafeModeBreach` warning.
  - **View-Level Masking**: When Safe Mode is active, `FolderCard` and `ObjectRowItem` mask/blur unsafe/unclassified thumbnails, backed by the UI shield button (`toggle_safe_mode`) in `TopBar` and `PrivacyTab` synchronized over `hotkey:notice` (`safe_mode_changed`).
  - **Auto-Tagging**: New imports containing restricted keywords are tagged `is_safe = false` (`SAFETY_SOURCE_AUTO_TAGGED`) during scan/import.

---

## 2. User Experience & Functionality

### User Stories

#### US-30.1: Toggle Safe Mode UI Filter

As a user, I want a quick toggle to hide/blur my unsafe mods so I can stream or share my screen without risk.

| ID        | Type        | Criteria                                                                                                                                                                  |
| --------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-30.1.1 | ✅ Positive | Given the Safe Mode shield icon is clicked, the frontend immediately filters out or blurs mods where `is_safe == false` from the Object List and Folder Grid.             |
| AC-30.1.2 | ✅ Positive | The backend does NOT perform any physical disk renames. `workspace_view_model` continues to serve the true disk state, relying on the frontend to apply the privacy mask. |

#### US-30.2: Auto-Tagging of Imported Mods

As a user, I want mods with known NSFW keywords in their names to be automatically marked as unsafe during import.

| ID        | Type        | Criteria                                                                                                                                             |
| --------- | ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-30.2.1 | ✅ Positive | Given an import containing a folder with a restricted keyword (e.g., "NSFW"), the scanner (`classify_safety`) automatically flags `is_safe = false`. |
| AC-30.2.2 | ✅ Positive | The `mods` table stores `is_safe = false` and this is reflected in the UI upon completion of the import batch.                                       |

#### US-30.3: Manual Safety Tagging

As a user, I want to manually override the safety tag of a mod or object.

| ID        | Type        | Criteria                                                                                                                                                        |
| --------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-30.3.1 | ✅ Positive | Given the user toggles the safety flag on a mod in the UI, the backend updates the `is_safe` column in the DB and writes the flag to `info.json` if applicable. |

---

## 3. Architecture & Technical Design

### Data Model

- **`mods` Table**: Contains `is_safe` (BOOLEAN).
- **`objects` Table**: Safety is derived dynamically or cached based on its children's safety status.
- **Backend View Model**: `workspace_read_model` maps nodes with `is_safe`, `contains_safe_mods`, and `contains_unsafe_mods`. The backend deliberately **leaves the preview selection independent of safety** (as verified in `workspace/tests/safety_filter.rs`), delegating the masking responsibility to the frontend.

### Component Interactions

1. **Frontend Grid/List**: Reads the `is_safe` property of each item. If Global Safe Mode is active, items with `is_safe == false` are either removed from the DOM or blurred using CSS `filter: blur()`.
2. **Scanner**: `services::scanner::sync::helpers::classify_safety` uses a dictionary of keywords to assign `SAFETY_SOURCE_AUTO_TAGGED`.
3. **Collections**: A Collection simply stores the array of `enabled_mod_ids`. When a Collection is applied, it physically enables the mods (removing `DISABLED ` prefix) regardless of their `is_safe` flag. The UI continues to mask them if Safe Mode is currently active.

### Removed Mechanisms (Historical)

- Legacy `switch_corridor` command (replaced by `toggle_safe_mode` + `prepare_safe_mode_transition` / `execute_safe_mode_transition`).
- Legacy UI PIN locking screen (`is_pinned` boot lock).
- Legacy `is_safe_context` collection partitioning (Safe Mode filtering applies dynamically against `effective_target_tree_nodes` and `is_safe` + `safety_source`).
