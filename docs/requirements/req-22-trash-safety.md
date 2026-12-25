# Epic 22: Trash Safety System

> **[2026-12-20] Architecture alignment:** The legacy app-managed `{app_data_dir}/trash/` directory, `list_trash`, `restore_mod`, and `TrashManagerModal` have been retired. All deletes go through the native OS Recycle Bin (`trash::delete` via sibling quarantine `.emmm-trash-<uuid>`), and EMMM tracks deleted entries in `action_history` / `action_history_steps` so `undo_history_action` can deterministically restore them via `trash::os_limited::{list, restore_all}` with `open_recycle_bin` as fallback.

## 1. Executive Summary

- **Problem Statement**: EMMM enforces a strict "no data loss" policy — hard-deleting mod folders with `fs::remove_dir_all` is never acceptable; accidental deletes must be recoverable via the OS Recycle Bin (`trash::delete`).
- **Proposed Solution**: Delete operations rename folders to a unique sibling quarantine key (`.emmm-trash-<uuid>`) and move them to the Windows Recycle Bin via `trash::delete`. Each delete records an `action_history` step (`move_to_recycle_bin`) storing the original path, quarantine path, and identity fingerprint so Undo can restore matching items from the OS Recycle Bin into a collision-free slot before atomic rename back, or open the system Recycle Bin via `open_recycle_bin` if missing or unavailable.
- **Success Criteria**:
  - Soft delete (move to OS Recycle Bin) completes in ≤ 500ms for a mod folder ≤ 1GB on SSD.
  - DB record is reconciled/purged cleanly with the trash move — never an orphaned DB record.
  - `preview_undo_history_action` deterministically checks OS Recycle Bin presence by `(original_parent, quarantine_name)` before attempting restore.
  - `undo_history_action` restores matching items into a collision-free quarantine slot and renames back without overwriting existing folders.
  - Hard delete never executes during normal delete workflows.

---

## 2. User Experience & Functionality

### User Stories

#### US-22.1: Soft Delete (Move to OS Recycle Bin)

As a user, I want clicking "Delete" to send the mod to the Recycle Bin, so that I can recover it from either EMMM History Undo or the OS Recycle Bin.

| ID        | Type        | Criteria                                                                                                                                                                                                     |
| --------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| AC-22.1.1 | ✅ Positive | Given a mod folder, when I delete via context menu and confirm, then the folder is renamed to `.emmm-trash-<uuid>`, moved to the OS Recycle Bin via `trash::delete`, and reconciled out of the DB in ≤ 500ms |
| AC-22.1.2 | ✅ Positive | Given the delete succeeds, then: (1) the `FolderCard` disappears after query invalidation/refetch, and (2) the parent Object's `total_count` and `enabled_count` decrement in the objectlist                 |
| AC-22.1.3 | ✅ Positive | Given a delete operation, then an `action_history` entry with step `move_to_recycle_bin` records `old_path`, `quarantine_path`, `expected_identity`, and `raw_info_json`                                     |
| AC-22.1.4 | ⚠️ Edge     | Given a mod folder that is in use by the game engine (file lock), when delete is attempted, then the OS returns a lock error; the app shows "Cannot delete — game may be running"; no partial move occurs    |

---

#### US-22.2: Deterministic Undo & OS Recycle Bin Fallback

As a user, I want to undo a deleted mod directly from History & Backups (or open the OS Recycle Bin when emptied/restored outside EMMM).

| ID        | Type        | Criteria                                                                                                                                                                                                    |
| --------- | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AC-22.2.1 | ✅ Positive | Given a recorded `move_to_recycle_bin` entry, when I open Undo Preview in History & Backups, then the backend checks `trash::os_limited::list()` matching `(original_parent, quarantine_name)`              |
| AC-22.2.2 | ✅ Positive | Given the item exists in the OS Recycle Bin and the original path is free, when I confirm Undo, then `trash::os_limited::restore_all` restores it into a collision-free slot and atomically renames it back |
| AC-22.2.3 | ❌ Negative | Given the original path now contains a different folder (conflict), then Undo is blocked to prevent data overwrite                                                                                          |
| AC-22.2.4 | ⚠️ Edge     | Given the item was emptied or moved outside EMMM, then Undo Preview marks `recycle_bin_found = false`, offers `skip_missing_recycle_bin` for batch actions, and exposes `open_recycle_bin` fallback         |

---

### Non-Goals

- No app-managed `{app_data_dir}/trash/` directory or custom `Empty Trash` command.
- No restoring items deleted outside of EMMM (users use the OS Recycle Bin directly via `open_recycle_bin`).
- No file-level restore inside EMMM History Undo (whole mod folder restore).

---

## 3. Technical Specifications

### Architecture Overview

```
delete_mod(game_id, folder_path) → Result<..., AppError>:
  1. Validate folder_path (canonicalize + starts_with mods_path)
  2. Acquire OperationLock(game_id) + WatcherSuppression(folder_path)
  3. Rename folder_path -> sibling .emmm-trash-<uuid>
  4. trash::delete(quarantine_path)
  5. Purge/reconcile DB record
  6. Fail-open: record action_history + move_to_recycle_bin step

undo_history_action(history_id, options) → Result<UndoActionResult, AppError>:
  1. Match trash::os_limited::list() item by (original_parent, .emmm-trash-<uuid>)
  2. Verify original_path does not exist (no-replace guard)
  3. trash::os_limited::restore_all() into collision-free quarantine slot
  4. Atomic rename_no_replace(restored_path, original_path)
  5. Reconcile disk state & mark step/entry undone
```

### Integration Points

| Component     | Detail                                                                                                                      |
| ------------- | --------------------------------------------------------------------------------------------------------------------------- |
| App Trash     | OS Recycle Bin via `trash::delete` (`trash_cmds.rs::delete_mod`, `open_recycle_bin`) — no app-managed `trash/` store        |
| UI refresh    | Invalidation-only: the delete result publishes a runtime descriptor; the folder list refetches (no `setQueryData` patching) |
| DB Purge      | `DELETE FROM folders WHERE folder_path = ?` — in same `sqlx` transaction as trash move                                      |
| Trash Manager | System Recycle Bin launched via `%SystemRoot%\\explorer.exe shell:RecycleBinFolder` (`open_recycle_bin`)                    |

### Security & Privacy

- **`folder_path` validated** before any operation — `canonicalize()` + `starts_with(mods_path)` — no arbitrary path deletion possible.
- **Hard delete (`fs::remove_dir_all`) only executes after explicit "Empty Trash" secondary confirmation** — never called during a normal delete workflow.
- **Restore collision guard** runs inside `OperationLock` — check and move are atomic.

---

## 4. Dependencies

- **Blocked by**: Epic 13 (Core Mod Ops — delete action entry point), Epic 14 (Bulk Operations — `bulk_delete_mods`), Epic 15 (Context Menu — delete trigger), Epic 28 (File Watcher — WatcherSuppression).
- **Blocks**: Nothing — leaf safety system.
