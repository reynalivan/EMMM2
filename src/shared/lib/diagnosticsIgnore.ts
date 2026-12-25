export type IgnorableCategoryId =
  'libraries' | 'broken_files' | 'ini_audit' | 'heavy_mods' | 'folder_conflicts' | 'hash_conflicts';

export type IgnorableItemScope = 'libraries' | 'broken_files' | 'ini_audit' | 'heavy_mods';

export const DIAGNOSTICS_IGNORED_EVENT = 'emmm:diagnostics-ignored-changed';

function categoryStorageKey(gameId: string): string {
  return `emmm:diagnostics:ignored:${gameId}`;
}

function itemStorageKey(gameId: string): string {
  return `emmm:diagnostics:ignored-items:${gameId}`;
}

function dispatchChanged(gameId: string): void {
  if (typeof window === 'undefined') return;
  window.dispatchEvent(new CustomEvent(DIAGNOSTICS_IGNORED_EVENT, { detail: { gameId } }));
}

export function buildIgnoredItemKey(scope: IgnorableItemScope, itemId: string): string {
  return `${scope}:${itemId}`;
}

export function readIgnoredCategories(gameId: string | null): Set<IgnorableCategoryId> {
  if (!gameId || typeof window === 'undefined') return new Set();
  try {
    const raw = window.localStorage.getItem(categoryStorageKey(gameId));
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((item): item is IgnorableCategoryId => typeof item === 'string'));
  } catch {
    return new Set();
  }
}

export function writeIgnoredCategories(gameId: string, next: Set<IgnorableCategoryId>): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(categoryStorageKey(gameId), JSON.stringify(Array.from(next)));
    dispatchChanged(gameId);
  } catch {
    // Ignore storage quota errors silently.
  }
}

export function toggleIgnoredCategory(gameId: string, category: IgnorableCategoryId): boolean {
  const next = readIgnoredCategories(gameId);
  const nowIgnored = !next.has(category);
  if (nowIgnored) {
    next.add(category);
  } else {
    next.delete(category);
  }
  writeIgnoredCategories(gameId, next);
  return nowIgnored;
}

export function readIgnoredItems(gameId: string | null): Set<string> {
  if (!gameId || typeof window === 'undefined') return new Set();
  try {
    const raw = window.localStorage.getItem(itemStorageKey(gameId));
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((item): item is string => typeof item === 'string'));
  } catch {
    return new Set();
  }
}

export function writeIgnoredItems(gameId: string, next: Set<string>): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(itemStorageKey(gameId), JSON.stringify(Array.from(next)));
    dispatchChanged(gameId);
  } catch {
    // Ignore storage quota errors silently.
  }
}

export function toggleIgnoredItem(
  gameId: string,
  scope: IgnorableItemScope,
  itemId: string,
): boolean {
  const key = buildIgnoredItemKey(scope, itemId);
  const next = readIgnoredItems(gameId);
  const nowIgnored = !next.has(key);
  if (nowIgnored) {
    next.add(key);
  } else {
    next.delete(key);
  }
  writeIgnoredItems(gameId, next);
  return nowIgnored;
}
