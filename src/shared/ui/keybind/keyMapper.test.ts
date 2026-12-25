import { describe, expect, it } from 'vitest';
import { mapBrowserKeyTo3DMigoto, mapBrowserMouseButtonTo3DMigoto } from './keyMapper';

function keyEvent(key: string, code: string) {
  return { key, code } as unknown as KeyboardEvent;
}

describe('mapBrowserKeyTo3DMigoto', () => {
  it('ignores standalone modifiers and IME/dead keys', () => {
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Control', 'ControlLeft'))).toBeNull();
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Shift', 'ShiftLeft'))).toBeNull();
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Dead', 'BracketLeft'))).toBeNull();
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Process', 'KeyA'))).toBeNull();
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Unidentified', ''))).toBeNull();
  });

  it('maps Tab, lock keys, and OEM punctuation to validator-safe 3DMigoto tokens', () => {
    expect(mapBrowserKeyTo3DMigoto(keyEvent('Tab', 'Tab'))).toBe('VK_TAB');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('CapsLock', 'CapsLock'))).toBe('VK_CAPITAL');
    expect(mapBrowserKeyTo3DMigoto(keyEvent(';', 'Semicolon'))).toBe('VK_OEM_1');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('=', 'Equal'))).toBe('VK_OEM_PLUS');
    expect(mapBrowserKeyTo3DMigoto(keyEvent(',', 'Comma'))).toBe('VK_OEM_COMMA');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('-', 'Minus'))).toBe('VK_OEM_MINUS');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('.', 'Period'))).toBe('VK_OEM_PERIOD');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('/', 'Slash'))).toBe('VK_OEM_2');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('`', 'Backquote'))).toBe('VK_OEM_3');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('\\', 'Backslash'))).toBe('VK_OEM_5');
    expect(mapBrowserKeyTo3DMigoto(keyEvent("'", 'Quote'))).toBe('VK_OEM_7');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('{', 'BracketLeft'))).toBe('[');
    expect(mapBrowserKeyTo3DMigoto(keyEvent('}', 'BracketRight'))).toBe(']');
  });

  it('rejects non-ASCII characters', () => {
    expect(mapBrowserKeyTo3DMigoto(keyEvent('é', ''))).toBeNull();
  });

  it('maps secondary and side mouse buttons without hijacking left-click', () => {
    expect(mapBrowserMouseButtonTo3DMigoto(0)).toBeNull();
    expect(mapBrowserMouseButtonTo3DMigoto(1)).toBe('VK_MBUTTON');
    expect(mapBrowserMouseButtonTo3DMigoto(2)).toBe('VK_RBUTTON');
    expect(mapBrowserMouseButtonTo3DMigoto(3)).toBe('VK_XBUTTON1');
    expect(mapBrowserMouseButtonTo3DMigoto(4)).toBe('VK_XBUTTON2');
  });
});
