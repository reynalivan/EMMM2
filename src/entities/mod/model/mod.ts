import type { UpdateCarryoverOptions } from '@/shared/api/tauri/bindings';

/** Default mod update carry-over preferences (preserve metadata, custom preview, and INI keybinds). */
export const DEFAULT_UPDATE_CARRYOVER: UpdateCarryoverOptions = {
  preserve_info_json: true,
  preserve_custom_preview: true,
  preserve_ini_keybinds: true,
};

/**
 * Frontend-only vocabulary for the mod explorer.
 *
 * Wire types are NOT re-exported here — import them from their real source:
 * `types/object` (folders, info.json, conflicts) or `types/scanner` (bulk
 * results, trash, dup scan), both of which sit directly on `bindings.gen`.
 */

/** Sort field for mod folder listing. */
export type SortField = 'name' | 'modified_at' | 'size_bytes';

/** Sort direction. */
export type SortOrder = 'asc' | 'desc';

/** Explorer view mode. */
export type ViewMode = 'grid' | 'compact' | 'list' | 'cards3d';

/** What happens to a mod's enabled state when it is moved to another object. */
export type MoveStatus = 'disabled' | 'only-enable' | 'keep';
