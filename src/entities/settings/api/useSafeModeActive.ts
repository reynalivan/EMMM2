import { useSettingsValue } from './useSettings';

/** Canonical selector for whether runtime Safe Mode is active for `gameId`. */
export function useSafeModeActive(gameId: string | null | undefined): boolean {
  const { settings } = useSettingsValue();
  return Boolean(gameId && settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
}
