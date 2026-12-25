import { isValidKeyToken } from './keybindingValidator';

/**
 * Maps a standard browser KeyboardEvent to a 3DMigoto valid key string.
 */
export function mapBrowserKeyTo3DMigoto(event: React.KeyboardEvent | KeyboardEvent): string | null {
  const code = event.code;
  const key = event.key;

  // Ignore modifier keys and IME/unidentified placeholders as standalone main keys.
  if (
    key === 'Shift' ||
    key === 'Control' ||
    key === 'Alt' ||
    key === 'Meta' ||
    key === 'OS' ||
    key === 'Dead' ||
    key === 'Process' ||
    key === 'Unidentified'
  ) {
    return null;
  }

  // Handle Numpad codes specifically
  if (code.startsWith('Numpad')) {
    const numMatch = code.match(/^Numpad(\d)$/);
    if (numMatch) {
      return `VK_NUMPAD${numMatch[1]}`;
    }
    switch (code) {
      case 'NumpadMultiply':
        return 'VK_MULTIPLY';
      case 'NumpadAdd':
        return 'VK_ADD';
      case 'NumpadSubtract':
        return 'VK_SUBTRACT';
      case 'NumpadDecimal':
        return 'VK_DECIMAL';
      case 'NumpadDivide':
        return 'VK_DIVIDE';
      case 'NumpadEnter':
        return 'VK_RETURN';
    }
  }

  // Handle function keys F1-F24
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(key)) {
    return `VK_${key.toUpperCase()}`;
  }

  // Map known special keys to Virtual Keys (VK_*)
  const specialKeyMap: Record<string, string> = {
    Tab: 'VK_TAB',
    CapsLock: 'VK_CAPITAL',
    NumLock: 'VK_NUMLOCK',
    ScrollLock: 'VK_SCROLL',
    ArrowUp: 'VK_UP',
    ArrowDown: 'VK_DOWN',
    ArrowLeft: 'VK_LEFT',
    ArrowRight: 'VK_RIGHT',
    Escape: 'VK_ESCAPE',
    Enter: 'VK_RETURN',
    ' ': 'VK_SPACE',
    Backspace: 'VK_BACK',
    Delete: 'VK_DELETE',
    Insert: 'VK_INSERT',
    Home: 'VK_HOME',
    End: 'VK_END',
    PageUp: 'VK_PRIOR',
    PageDown: 'VK_NEXT',
    ContextMenu: 'VK_APPS',
    Pause: 'VK_PAUSE',
    PrintScreen: 'VK_SNAPSHOT',
    Clear: 'VK_CLEAR',
  };

  if (specialKeyMap[key]) {
    return specialKeyMap[key];
  }

  if (code.startsWith('Key')) {
    return code.replace('Key', '').toUpperCase();
  }

  if (code.startsWith('Digit')) {
    return code.replace('Digit', '');
  }

  // Map physical punctuation keys by `code` using canonical VK_OEM_* tokens accepted by 3DMigoto.
  const codeMap: Record<string, string> = {
    Semicolon: 'VK_OEM_1',
    Equal: 'VK_OEM_PLUS',
    Comma: 'VK_OEM_COMMA',
    Minus: 'VK_OEM_MINUS',
    Period: 'VK_OEM_PERIOD',
    Slash: 'VK_OEM_2',
    Backquote: 'VK_OEM_3',
    BracketLeft: '[',
    Backslash: 'VK_OEM_5',
    BracketRight: ']',
    Quote: 'VK_OEM_7',
  };
  if (codeMap[code]) {
    return codeMap[code];
  }

  if (key.length === 1) {
    const candidate = key.toUpperCase();
    return isValidKeyToken(candidate) ? candidate : null;
  }

  const candidate = key.toUpperCase();
  return isValidKeyToken(candidate) ? candidate : null;
}

/**
 * Maps a non-primary MouseEvent button to its 3DMigoto virtual key token.
 * Primary left-click is intentionally excluded so clicking the capture box focuses it.
 */
export function mapBrowserMouseButtonTo3DMigoto(button: number): string | null {
  switch (button) {
    case 1:
      return 'VK_MBUTTON';
    case 2:
      return 'VK_RBUTTON';
    case 3:
      return 'VK_XBUTTON1';
    case 4:
      return 'VK_XBUTTON2';
    default:
      return null;
  }
}
