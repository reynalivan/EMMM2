/** Shared game configuration types for the EMMM frontend. */

export type {
  DirectLoaderConfigStatusDto,
  GameConfig,
  LaunchMode,
  RestoreVanillaResultDto,
  StandaloneLaunchTarget,
  VanillaLaunchStateDto,
  XxmiRuntimeStatusDto,
} from '@/shared/api/tauri/bindings.gen';

/**
 * Numeric on the wire (Rust `serde_repr`): the generated bindings type this as
 * plain `number`; this enum is the frontend-side domain vocabulary for it.
 */
export enum GameType {
  GIMI = 0,
  SRMI = 1,
  WWMI = 2,
  ZZMI = 3,
  EFMI = 4,
  HIMI = 5,
}

/** Get the string identifier for a GameType (e.g. 0 -> "GIMI"). */
export function getGameTypeKey(type: GameType): string {
  return GameType[type];
}

/**
 * Single source of truth for game types.
 * Keep in sync with Rust `XXMI_TARGETS` in `src-tauri/src/services/validator.rs`.
 */
export const GAME_OPTIONS = [
  { value: 'GIMI', label: 'GIMI', badgeColor: 'badge-primary' },
  { value: 'SRMI', label: 'SRMI', badgeColor: 'badge-secondary' },
  { value: 'WWMI', label: 'WWMI', badgeColor: 'badge-accent' },
  { value: 'ZZMI', label: 'ZZMI', badgeColor: 'badge-info' },
  { value: 'EFMI', label: 'EFMI', badgeColor: 'badge-warning' },
  { value: 'HIMI', label: 'HIMI', badgeColor: 'badge-neutral' },
] as const;
