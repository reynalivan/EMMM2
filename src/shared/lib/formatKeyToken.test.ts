import { describe, expect, it } from 'vitest';
import {
  extractSameBaseBackModifier,
  formatBackHintText,
  formatKeyDisplay,
  formatKeyTokens,
  formatSingleKeyToken,
} from './formatKeyToken';

describe('formatKeyToken', () => {
  it('humanizes common Win32 VK_* tokens and numpad/function keys', () => {
    expect(formatSingleKeyToken('VK_UP')).toBe('↑');
    expect(formatSingleKeyToken('vk_return')).toBe('↵');
    expect(formatSingleKeyToken('VK_ESCAPE')).toBe('ESC');
    expect(formatSingleKeyToken('VK_NUMPAD5')).toBe('Num5');
    expect(formatSingleKeyToken('VK_F12')).toBe('F12');
    expect(formatSingleKeyToken('K')).toBe('K');
  });

  it('strips no_modifiers noise while preserving real modifiers', () => {
    expect(formatKeyTokens('no_modifiers VK_RIGHT')).toEqual(['→']);
    expect(formatKeyTokens('no_modifiers CTRL VK_SHIFT K')).toEqual(['CTRL', 'Shift', 'K']);
    expect(formatKeyDisplay('ctrl+VK_MBUTTON')).toBe('ctrl + Middle Click');
    expect(formatKeyDisplay('no_modifiers VK_LEFT')).toBe('←');
    expect(formatKeyDisplay(null)).toBe('');
  });

  it('extracts compact same-base back modifiers without duplicating base keys', () => {
    expect(extractSameBaseBackModifier('no_alt 6', 'alt 6')).toBe('Alt');
    expect(extractSameBaseBackModifier('Z', 'shift Z')).toBe('Shift');
    expect(extractSameBaseBackModifier('C', 'shift Z')).toBeNull();
    expect(formatBackHintText('no_alt 6', 'alt 6')).toBe('Alt');
    expect(formatBackHintText('C', 'shift Z')).toBe('Shift + Z');
    expect(formatBackHintText(']', '[')).toBe('[');
    expect(formatBackHintText('K', null)).toBeNull();
  });
});
