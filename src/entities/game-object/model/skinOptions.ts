import type { StoredCustomSkin } from '@/shared/api/tauri/bindings.gen';

/**
 * Normalizes and deduplicates sub-skin options case-insensitively.
 * Always includes `"Default"` when `includeDefault` is true so users can
 * assign mods to the default skin even when an object defines no `custom_skins`.
 */
export function normalizeSkinOptions(
  customSkins: readonly StoredCustomSkin[] | null | undefined,
  extraSkins: readonly (string | null | undefined)[] = [],
  includeDefault = false,
): string[] {
  const names: string[] = [];
  const seen = new Set<string>();
  const add = (value: string | null | undefined) => {
    const trimmed = value?.trim();
    if (!trimmed) return;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) return;
    seen.add(key);
    names.push(trimmed);
  };
  if (includeDefault) {
    add('Default');
  }
  if (Array.isArray(customSkins)) {
    for (const skin of customSkins) {
      add(skin?.name);
    }
  }
  for (const extra of extraSkins) {
    add(extra);
  }
  return names;
}
