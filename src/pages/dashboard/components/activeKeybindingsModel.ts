import type { ActiveKeyBinding } from '@/entities/settings';

export interface KeybindingGroup {
  folderPath: string;
  modName: string;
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
