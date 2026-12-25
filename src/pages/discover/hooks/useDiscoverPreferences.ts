import { useEffect, useState } from 'react';
import type { NsfwMode } from '../types';

export const GAME_TYPE_TO_GB_ID: Record<number, number> = {
  0: 8552, // Gimi
  1: 18366, // Srmi
  2: 20357, // Wwmi
  3: 19567, // Zzmi
  4: 21842, // Efmi
  5: 10349, // Himi
};

export const NSFW_MODE_STORAGE_KEY = 'emmm:discover:nsfw_mode';
export const HIDE_DOWNLOADED_STORAGE_KEY = 'emmm:discover:hide_downloaded';
export const DETAIL_PANEL_WIDTH_STORAGE_KEY = 'emmm:discover:detail_panel_width';
export const RAIL_COLLAPSED_STORAGE_KEY = 'emmm:discover:rail_collapsed';
export const DEFAULT_DETAIL_PANEL_WIDTH = 600;
export const MIN_DETAIL_PANEL_WIDTH = 420;
export const MAX_DETAIL_PANEL_WIDTH = 960;

export function clampDetailPanelWidth(width: number, viewportWidth?: number): number {
  const dynamicMax = viewportWidth
    ? Math.max(
        MIN_DETAIL_PANEL_WIDTH,
        Math.min(MAX_DETAIL_PANEL_WIDTH, Math.floor(viewportWidth * 0.62)),
      )
    : MAX_DETAIL_PANEL_WIDTH;
  if (!Number.isFinite(width)) return DEFAULT_DETAIL_PANEL_WIDTH;
  return Math.max(MIN_DETAIL_PANEL_WIDTH, Math.min(dynamicMax, Math.round(width)));
}

export function readStoredDetailPanelWidth(): number {
  try {
    const raw = window.localStorage.getItem(DETAIL_PANEL_WIDTH_STORAGE_KEY);
    if (!raw) return DEFAULT_DETAIL_PANEL_WIDTH;
    const parsed = Number(raw);
    return clampDetailPanelWidth(parsed, window.innerWidth);
  } catch {
    return DEFAULT_DETAIL_PANEL_WIDTH;
  }
}

export function readStoredNsfwMode(): NsfwMode {
  try {
    const val = window.localStorage.getItem(NSFW_MODE_STORAGE_KEY);
    if (val === 'blur' || val === 'hide' || val === 'show') return val;
  } catch {
    // Ignore storage access errors in restricted environments.
  }
  return 'blur';
}

export function readStoredHideDownloaded(): boolean {
  try {
    return window.localStorage.getItem(HIDE_DOWNLOADED_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

export function readStoredRailCollapsed(): boolean {
  try {
    return window.localStorage.getItem(RAIL_COLLAPSED_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

export function useStoredState<T>(
  key: string,
  read: () => T,
  serialize: (value: T) => string,
): [T, (next: T | ((prev: T) => T)) => void] {
  const [value, setValue] = useState<T>(read);
  useEffect(() => {
    try {
      window.localStorage.setItem(key, serialize(value));
    } catch {
      // Ignore storage access errors.
    }
  }, [key, serialize, value]);
  return [value, setValue];
}

export const serializeBoolean = (v: boolean) => String(v);
export const serializeNsfwMode = (v: NsfwMode) => v;
export const serializeNumber = (v: number) => String(v);

export function parseDownloadEpochSecs(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const normalized = /(?:Z|[+-]\d{2}:?\d{2})$/.test(trimmed) ? trimmed : `${trimmed}Z`;
  const ms = Date.parse(normalized);
  return Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
}
