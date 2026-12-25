import { describe, expect, it } from 'vitest';
import {
  canonicalize3dmigotoBinding,
  formatKeyTokenLabel,
  formatKeybindDisplay,
  formatOsShortcutFromKeyEvent,
  splitKeybindTokens,
} from './keybindLabels';

describe('keybindLabels', () => {
  it('maps opaque VK_OEM_* and navigation tokens to readable keycaps', () => {
    expect(formatKeyTokenLabel('VK_OEM_1')).toBe(';');
    expect(formatKeyTokenLabel('VK_OEM_3')).toBe('`');
    expect(formatKeyTokenLabel('VK_OEM_5')).toBe('\\');
    expect(formatKeyTokenLabel('VK_PRIOR')).toBe('Page Up');
    expect(formatKeyTokenLabel('VK_NEXT')).toBe('Page Down');
    expect(formatKeyTokenLabel('VK_MBUTTON')).toBe('Middle Click');
    expect(formatKeyTokenLabel('VK_NUMPAD7')).toBe('Numpad 7');
    expect(formatKeyTokenLabel('VK_F9')).toBe('F9');
    expect(formatKeyTokenLabel('[')).toBe('[');
  });

  it('strips noisy no_* modifiers by default and allows preserving them when requested', () => {
    expect(formatKeybindDisplay('no_ctrl no_alt no_shift VK_OEM_3')).toEqual({
      display: '`',
      raw: 'no_ctrl no_alt no_shift VK_OEM_3',
      hasFriendlyHint: true,
    });
    expect(
      formatKeybindDisplay('no_ctrl no_alt no_shift VK_OEM_3', { stripNoModifierNoise: false }),
    ).toEqual({
      display: 'no_ctrl no_alt no_shift `',
      raw: 'no_ctrl no_alt no_shift VK_OEM_3',
      hasFriendlyHint: true,
    });
    expect(formatKeybindDisplay('CTRL+[')).toEqual({
      display: 'Ctrl [',
      raw: 'CTRL+[',
      hasFriendlyHint: false,
    });
  });

  it('canonicalizes equivalent 3DMigoto bindings consistently', () => {
    expect(canonicalize3dmigotoBinding('ctrl alt VK_F1', { expandNoModifiers: true })).toBe(
      'alt ctrl F1',
    );
    expect(canonicalize3dmigotoBinding('menu+control+F1', { expandNoModifiers: true })).toBe(
      'alt ctrl F1',
    );
    expect(canonicalize3dmigotoBinding('VK_F1', { uppercaseJoin: true })).toBe('F1');
    expect(splitKeybindTokens('ctrl + k')).toEqual(['ctrl', 'k']);
    expect(splitKeybindTokens('ctrl++')).toEqual(['ctrl', '+']);
    expect(splitKeybindTokens('+')).toEqual(['+']);
  });

  it('formats OS global shortcuts from keydown events consistently', () => {
    expect(
      formatOsShortcutFromKeyEvent({
        key: 'w',
        code: 'KeyW',
        ctrlKey: false,
        shiftKey: false,
        altKey: true,
      }),
    ).toBe('Alt+W');
    expect(
      formatOsShortcutFromKeyEvent({
        key: 'Control',
        code: 'ControlLeft',
        ctrlKey: true,
        shiftKey: false,
        altKey: false,
      }),
    ).toBeNull();
  });
});
