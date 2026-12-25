import type { TFunction } from 'i18next';
import type { HotkeyConfig, KeyViewerConfig } from '@/entities/settings';
import type { PresetHotkeyBinding } from '@/shared/api/tauri/bindings';
import { canonicalize3dmigotoBinding } from '@/shared/lib/keybindLabels';

export interface ReservedBinding {
  label: string;
  key: string;
}

/** Detect local duplicates and collisions with known runtime bindings. */
export function detectConflicts(
  config: HotkeyConfig,
  reserved: ReservedBinding[],
  t: TFunction,
): string[] {
  const bindings: [string, string][] = [
    [t('settings:hotkeys.labels.safe_mode'), config.safe_mode ?? ''],
    [t('settings:hotkeys.labels.next_preset'), config.next_preset ?? ''],
    [t('settings:hotkeys.labels.prev_preset'), config.prev_preset ?? ''],
    [t('settings:hotkeys.labels.toggle_overlay'), config.toggle_overlay ?? ''],
  ];

  const conflicts: string[] = [];
  for (let i = 0; i < bindings.length; i++) {
    for (let j = i + 1; j < bindings.length; j++) {
      if (bindings[i][1].toLowerCase() === bindings[j][1].toLowerCase()) {
        conflicts.push(
          t('settings:hotkeys.conflicts.message', {
            label1: bindings[i][0],
            label2: bindings[j][0],
            key: bindings[i][1],
          }),
        );
      }
    }
  }
  for (const [label, key] of bindings) {
    for (const runtime of reserved) {
      if (key.trim() && key.trim().toLowerCase() === runtime.key.trim().toLowerCase()) {
        conflicts.push(
          t('settings:hotkeys.conflicts.reserved_message', {
            label,
            runtime: runtime.label,
            key,
          }),
        );
      }
    }
  }
  return conflicts;
}

/** Detect collisions among per-game Preset shortcuts, global hotkeys, and runtime keys. */
export function detectPresetShortcutConflicts(
  config: HotkeyConfig,
  reserved: ReservedBinding[],
  activeGameId: string | null,
  presetShortcuts: ReadonlyArray<PresetHotkeyBinding>,
  collectionNamesById: ReadonlyMap<string, string>,
  t: TFunction,
): string[] {
  if (!activeGameId || presetShortcuts.length === 0) return [];

  const activePresets = presetShortcuts.filter(
    (entry) => entry.game_id === activeGameId && (entry.enabled ?? true),
  );
  if (activePresets.length === 0) return [];

  const presetLabel = (entry: PresetHotkeyBinding) =>
    collectionNamesById.get(entry.collection_id) ?? entry.collection_id;

  const globalBindings: [string, string][] = [
    [t('settings:hotkeys.labels.safe_mode'), config.safe_mode ?? ''],
    [t('settings:hotkeys.labels.next_preset'), config.next_preset ?? ''],
    [t('settings:hotkeys.labels.prev_preset'), config.prev_preset ?? ''],
    [t('settings:hotkeys.labels.toggle_overlay'), config.toggle_overlay ?? ''],
  ];

  const conflicts: string[] = [];
  for (let i = 0; i < activePresets.length; i++) {
    const first = activePresets[i];
    const firstKey = first.shortcut.trim().toLowerCase();
    if (!firstKey) continue;

    for (let j = i + 1; j < activePresets.length; j++) {
      const second = activePresets[j];
      if (second.shortcut.trim().toLowerCase() === firstKey) {
        conflicts.push(
          t('settings:hotkeys.conflicts.message', {
            label1: presetLabel(first),
            label2: presetLabel(second),
            key: first.shortcut,
          }),
        );
      }
    }

    for (const [label, key] of globalBindings) {
      if (key.trim() && key.trim().toLowerCase() === firstKey) {
        conflicts.push(
          t('settings:hotkeys.conflicts.message', {
            label1: presetLabel(first),
            label2: label,
            key: first.shortcut,
          }),
        );
      }
    }

    for (const runtime of reserved) {
      if (runtime.key.trim() && runtime.key.trim().toLowerCase() === firstKey) {
        conflicts.push(
          t('settings:hotkeys.conflicts.reserved_message', {
            label: presetLabel(first),
            runtime: runtime.label,
            key: first.shortcut,
          }),
        );
      }
    }
  }
  return conflicts;
}

/** Detect collisions involving configurable KeyViewer page navigation keys. */
export function detectKeyviewerPageConflicts(
  keyviewer: KeyViewerConfig,
  hotkeys: HotkeyConfig,
  reserved: ReservedBinding[],
  t: TFunction,
): string[] {
  const prevRaw = (keyviewer.page_prev_key ?? 'VK_PRIOR').trim();
  const nextRaw = (keyviewer.page_next_key ?? 'VK_NEXT').trim();
  const canonicalize = (val: string) =>
    canonicalize3dmigotoBinding(val, { expandNoModifiers: true }).toLowerCase();
  const prevCanon = canonicalize(prevRaw);
  const nextCanon = canonicalize(nextRaw);
  const prevLabel = t('settings:hotkeys.labels.page_prev_key');
  const nextLabel = t('settings:hotkeys.labels.page_next_key');
  const conflicts: string[] = [];

  if (prevCanon && nextCanon && prevCanon === nextCanon) {
    conflicts.push(
      t('settings:hotkeys.conflicts.message', {
        label1: prevLabel,
        label2: nextLabel,
        key: prevRaw,
      }),
    );
  }

  const others: [string, string][] = [
    [t('settings:hotkeys.labels.toggle_overlay'), hotkeys.toggle_overlay ?? ''],
    [t('settings:hotkeys.labels.safe_mode'), hotkeys.safe_mode ?? ''],
    [t('settings:hotkeys.labels.next_preset'), hotkeys.next_preset ?? ''],
    [t('settings:hotkeys.labels.prev_preset'), hotkeys.prev_preset ?? ''],
  ];

  const pageEntries: [string, string, string][] = [
    [prevLabel, prevRaw, prevCanon],
    [nextLabel, nextRaw, nextCanon],
  ];

  for (const [pageLabel, pageRaw, pageCanon] of pageEntries) {
    if (!pageCanon) continue;
    for (const [otherLabel, otherRaw] of others) {
      if (canonicalize(otherRaw) === pageCanon) {
        conflicts.push(
          t('settings:hotkeys.conflicts.message', {
            label1: pageLabel,
            label2: otherLabel,
            key: pageRaw,
          }),
        );
      }
    }
    for (const runtime of reserved) {
      if (canonicalize(runtime.key) === pageCanon) {
        conflicts.push(
          t('settings:hotkeys.conflicts.reserved_message', {
            label: pageLabel,
            runtime: runtime.label,
            key: pageRaw,
          }),
        );
      }
    }
  }

  return conflicts;
}
