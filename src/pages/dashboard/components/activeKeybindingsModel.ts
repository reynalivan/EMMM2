import type { ActiveKeyBinding } from '@/entities/settings';

export const KEYBINDING_DESKTOP_GRID =
  'grid grid-cols-[minmax(12rem,1.4fr)_minmax(12rem,1.2fr)] items-center gap-3 pl-3';

export interface KeybindingGroup {
  folderPath: string;
  modName: string;
  objectType: string | null;
  alias: string | null;
  keybindings: ActiveKeyBinding[];
}

export type KeybindingListItem =
  | { type: 'group'; group: KeybindingGroup }
  | {
      type: 'binding';
      keybinding: ActiveKeyBinding;
    };

export type EditableFieldName = 'key' | 'back';

export function keybindingKey(keybinding: ActiveKeyBinding): string {
  return `${keybinding.folder_path}:${keybinding.section_name}:${keybinding.key ?? ''}:${keybinding.back ?? ''}`;
}

export function getEditingField(
  target: { gameId: string; keybinding: ActiveKeyBinding; field: EditableFieldName } | null,
  gameId: string,
  keybinding: ActiveKeyBinding,
): EditableFieldName | null {
  return target?.gameId === gameId && keybindingKey(target.keybinding) === keybindingKey(keybinding)
    ? target.field
    : null;
}
