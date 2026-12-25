import type { DashboardPayload } from '../model/dashboard';

const STORAGE_KEY = 'emmm:dashboard-snapshot:v1';
const MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;

export interface CachedDashboardSnapshot {
  gameId: string;
  savedAt: number;
  payload: DashboardPayload;
}

function isValidPayload(value: unknown): value is DashboardPayload {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Partial<DashboardPayload>;
  return (
    Boolean(candidate.stats && typeof candidate.stats.total_mods === 'number') &&
    typeof candidate.duplicate_waste_bytes === 'number' &&
    Array.isArray(candidate.category_distribution) &&
    Array.isArray(candidate.recent_mods) &&
    Array.isArray(candidate.object_mod_counts)
  );
}

export function readDashboardSnapshot(): CachedDashboardSnapshot | null {
  if (typeof window === 'undefined' || !window.localStorage) return null;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<CachedDashboardSnapshot>;
    if (
      typeof parsed.gameId !== 'string' ||
      !parsed.gameId ||
      typeof parsed.savedAt !== 'number' ||
      Date.now() - parsed.savedAt > MAX_AGE_MS ||
      !isValidPayload(parsed.payload) ||
      parsed.payload.stats.total_games === 0
    ) {
      return null;
    }
    return {
      gameId: parsed.gameId,
      savedAt: parsed.savedAt,
      payload: parsed.payload,
    };
  } catch {
    return null;
  }
}

export function writeDashboardSnapshot(gameId: string, payload: DashboardPayload): void {
  if (typeof window === 'undefined' || !window.localStorage || !gameId) return;
  if (!isValidPayload(payload) || payload.stats.total_games === 0) {
    clearDashboardSnapshot();
    return;
  }
  try {
    const entry: CachedDashboardSnapshot = {
      gameId,
      savedAt: Date.now(),
      payload,
    };
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(entry));
  } catch {
    // Ignore storage quota or restricted webview storage errors.
  }
}

export function clearDashboardSnapshot(): void {
  if (typeof window === 'undefined' || !window.localStorage) return;
  try {
    window.localStorage.removeItem(STORAGE_KEY);
  } catch {
    // Ignore storage errors.
  }
}
