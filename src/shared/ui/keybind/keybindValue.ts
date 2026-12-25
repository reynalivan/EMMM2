import { KEYBIND_MODIFIER_TOKENS, tokenizeKeybind } from './keybindingValidator';

export interface KeybindModifierState {
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  noCtrl: boolean;
  noAlt: boolean;
  noShift: boolean;
}

export interface ParsedKeybindValue extends KeybindModifierState {
  mainKey: string | null;
}

export function parseKeybindValue(value: string): ParsedKeybindValue {
  const tokens = tokenizeKeybind(value);
  if (tokens.length === 0) {
    return {
      ctrlKey: false,
      altKey: false,
      shiftKey: false,
      noCtrl: false,
      noAlt: false,
      noShift: false,
      mainKey: '',
    };
  }

  const lastToken = tokens[tokens.length - 1]!;
  const isTrailingModifier = KEYBIND_MODIFIER_TOKENS.has(lastToken.toLowerCase());
  const modifierTokens = isTrailingModifier ? tokens : tokens.slice(0, -1);
  const modifierSet = new Set<string>();
  for (const token of modifierTokens) {
    const lower = token.toLowerCase();
    if (KEYBIND_MODIFIER_TOKENS.has(lower)) {
      modifierSet.add(lower);
    }
  }
  const hasNoModifiers = modifierSet.has('no_modifiers');

  return {
    ctrlKey: modifierSet.has('ctrl') && !modifierSet.has('no_ctrl') && !hasNoModifiers,
    altKey: modifierSet.has('alt') && !modifierSet.has('no_alt') && !hasNoModifiers,
    shiftKey: modifierSet.has('shift') && !modifierSet.has('no_shift') && !hasNoModifiers,
    noCtrl: modifierSet.has('no_ctrl') || hasNoModifiers,
    noAlt: modifierSet.has('no_alt') || hasNoModifiers,
    noShift: modifierSet.has('no_shift') || hasNoModifiers,
    mainKey: isTrailingModifier ? null : lastToken.toUpperCase(),
  };
}

export function formatKeybindValue(state: KeybindModifierState, mainKey: string): string {
  const parts: string[] = [];

  if (state.ctrlKey) parts.push('ctrl');
  if (state.noCtrl && !state.ctrlKey) parts.push('no_ctrl');

  if (state.altKey) parts.push('alt');
  if (state.noAlt && !state.altKey) parts.push('no_alt');

  if (state.shiftKey) parts.push('shift');
  if (state.noShift && !state.shiftKey) parts.push('no_shift');

  parts.push(mainKey);
  return parts.join(' ');
}
