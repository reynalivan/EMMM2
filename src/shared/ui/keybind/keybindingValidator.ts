export const KEYBIND_MODIFIER_TOKENS = new Set([
  'ctrl',
  'control',
  'lctrl',
  'rctrl',
  'lcontrol',
  'rcontrol',
  'alt',
  'lalt',
  'ralt',
  'menu',
  'lmenu',
  'rmenu',
  'shift',
  'lshift',
  'rshift',
  'no_ctrl',
  'no_alt',
  'no_shift',
  'no_modifiers',
]);

const MODIFIER_TOKENS = KEYBIND_MODIFIER_TOKENS;

const VALID_XINPUT_TOKENS = new Set([
  'XB_A',
  'XB_B',
  'XB_X',
  'XB_Y',
  'XB_LEFT_TRIGGER',
  'XB_RIGHT_TRIGGER',
  'XB_LEFT_SHOULDER',
  'XB_RIGHT_SHOULDER',
  'XB_LEFT_THUMB',
  'XB_RIGHT_THUMB',
  'XB_DPAD_UP',
  'XB_DPAD_DOWN',
  'XB_DPAD_LEFT',
  'XB_DPAD_RIGHT',
  'XB_START',
  'XB_BACK',
  'XB_GUIDE',
]);

const VALID_VK_NAMES = new Set([
  // Original VK
  'LBUTTON',
  'RBUTTON',
  'CANCEL',
  'MBUTTON',
  'XBUTTON1',
  'XBUTTON2',
  'BACK',
  'TAB',
  'CLEAR',
  'RETURN',
  'SHIFT',
  'CONTROL',
  'MENU',
  'PAUSE',
  'CAPITAL',
  // IME
  'KANA',
  'HANGUL',
  'IME_ON',
  'JUNJA',
  'FINAL',
  'HANJA',
  'KANJI',
  'IME_OFF',
  'ESCAPE',
  'CONVERT',
  'NONCONVERT',
  'ACCEPT',
  'MODECHANGE',
  'SPACE',
  'PRIOR',
  'NEXT',
  'END',
  'HOME',
  'LEFT',
  'UP',
  'RIGHT',
  'DOWN',
  'SELECT',
  'PRINT',
  'EXECUTE',
  'SNAPSHOT',
  'INSERT',
  'DELETE',
  'HELP',
  // Windows keys
  'LWIN',
  'RWIN',
  'APPS',
  'SLEEP',
  // Numpad
  'NUMPAD0',
  'NUMPAD1',
  'NUMPAD2',
  'NUMPAD3',
  'NUMPAD4',
  'NUMPAD5',
  'NUMPAD6',
  'NUMPAD7',
  'NUMPAD8',
  'NUMPAD9',
  'MULTIPLY',
  'ADD',
  'SEPARATOR',
  'SUBTRACT',
  'DECIMAL',
  'DIVIDE',
  // Function keys
  'F1',
  'F2',
  'F3',
  'F4',
  'F5',
  'F6',
  'F7',
  'F8',
  'F9',
  'F10',
  'F11',
  'F12',
  'F13',
  'F14',
  'F15',
  'F16',
  'F17',
  'F18',
  'F19',
  'F20',
  'F21',
  'F22',
  'F23',
  'F24',
  // Locks
  'NUMLOCK',
  'SCROLL',
  // Specific modifiers
  'LSHIFT',
  'RSHIFT',
  'LCONTROL',
  'RCONTROL',
  'LMENU',
  'RMENU',
  // Browser
  'BROWSER_BACK',
  'BROWSER_FORWARD',
  'BROWSER_REFRESH',
  'BROWSER_STOP',
  'BROWSER_SEARCH',
  'BROWSER_FAVORITES',
  'BROWSER_HOME',
  // Volume
  'VOLUME_MUTE',
  'VOLUME_DOWN',
  'VOLUME_UP',
  // Media
  'MEDIA_NEXT_TRACK',
  'MEDIA_PREV_TRACK',
  'MEDIA_STOP',
  'MEDIA_PLAY_PAUSE',
  // Launch
  'LAUNCH_MAIL',
  'LAUNCH_MEDIA_SELECT',
  'LAUNCH_APP1',
  'LAUNCH_APP2',
  // OEM
  'OEM_1',
  'OEM_PLUS',
  'OEM_COMMA',
  'OEM_MINUS',
  'OEM_PERIOD',
  'OEM_2',
  'OEM_3',
  'OEM_4',
  'OEM_5',
  'OEM_6',
  'OEM_7',
  'OEM_8',
  'OEM_102',
  'OEM_CLEAR',
  // Gamepad
  'GAMEPAD_A',
  'GAMEPAD_B',
  'GAMEPAD_X',
  'GAMEPAD_Y',
  'GAMEPAD_RIGHT_SHOULDER',
  'GAMEPAD_LEFT_SHOULDER',
  'GAMEPAD_LEFT_TRIGGER',
  'GAMEPAD_RIGHT_TRIGGER',
  'GAMEPAD_DPAD_UP',
  'GAMEPAD_DPAD_DOWN',
  'GAMEPAD_DPAD_LEFT',
  'GAMEPAD_DPAD_RIGHT',
  'GAMEPAD_MENU',
  'GAMEPAD_VIEW',
  'GAMEPAD_LEFT_THUMBSTICK_BUTTON',
  'GAMEPAD_RIGHT_THUMBSTICK_BUTTON',
  'GAMEPAD_LEFT_THUMBSTICK_UP',
  'GAMEPAD_LEFT_THUMBSTICK_DOWN',
  'GAMEPAD_LEFT_THUMBSTICK_RIGHT',
  'GAMEPAD_LEFT_THUMBSTICK_LEFT',
  'GAMEPAD_RIGHT_THUMBSTICK_UP',
  'GAMEPAD_RIGHT_THUMBSTICK_DOWN',
  'GAMEPAD_RIGHT_THUMBSTICK_RIGHT',
  'GAMEPAD_RIGHT_THUMBSTICK_LEFT',
  // Misc
  'PROCESSKEY',
  'PACKET',
  'ATTN',
  'CRSEL',
  'EXSEL',
  'EREOF',
  'PLAY',
  'ZOOM',
  'NONAME',
  'PA1',
  // UI Navigation
  'NAVIGATION_VIEW',
  'NAVIGATION_MENU',
  'NAVIGATION_UP',
  'NAVIGATION_DOWN',
  'NAVIGATION_LEFT',
  'NAVIGATION_RIGHT',
  'NAVIGATION_ACCEPT',
  'NAVIGATION_CANCEL',
  // Hangul alias
  'HANGEUL',
  // OEM extensions
  'OEM_NEC_EQUAL',
  'OEM_FJ_JISHO',
  'OEM_FJ_MASSHOU',
  'OEM_FJ_TOUROKU',
  'OEM_FJ_LOYA',
  'OEM_FJ_ROYA',
  // ABNT
  'ABNT_C1',
  'ABNT_C2',
  // Extended/legacy
  'OEM_AX',
  'ICO_HELP',
  'ICO_00',
  'ICO_CLEAR',
  // Nokia/Ericsson
  'OEM_RESET',
  'OEM_JUMP',
  'OEM_PA1',
  'OEM_PA2',
  'OEM_PA3',
  'OEM_WSCTRL',
  'OEM_CUSEL',
  'OEM_ATTN',
  'OEM_FINISH',
  'OEM_COPY',
  'OEM_AUTO',
  'OEM_ENLW',
  'OEM_BACKTAB',
]);

/**
 * Splits a 3DMigoto keybinding expression into tokens, supporting both
 * whitespace-delimited ("ctrl no_alt F1") and "+"-delimited ("CTRL+[", "CTRL++").
 */
export function tokenizeKeybind(value: string): string[] {
  const trimmed = value.trim();
  if (!trimmed) return [];

  const tokens: string[] = [];
  let current = '';
  let afterPlusDelimiter = false;

  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i]!;
    if (/\s/.test(ch)) {
      if (current) {
        tokens.push(current);
        current = '';
        afterPlusDelimiter = false;
      }
      continue;
    }

    if (ch === '+') {
      if (current) {
        tokens.push(current);
        current = '';
        afterPlusDelimiter = true;
      } else if (afterPlusDelimiter || tokens.length === 0) {
        tokens.push('+');
        afterPlusDelimiter = false;
      } else {
        afterPlusDelimiter = true;
      }
      continue;
    }

    current += ch;
    afterPlusDelimiter = false;
  }

  if (current) {
    tokens.push(current);
  }

  return tokens;
}

/**
 * Checks if a token is a valid single printable character, hex-code, or VK/XInput name.
 */
export function isValidKeyToken(token: string): boolean {
  if (!token) return false;

  const upperToken = token.toUpperCase();

  // 1. Single printable non-whitespace character (excluding INI comment delimiters ';' and '#')
  if (token.length === 1) {
    const charCode = token.charCodeAt(0);
    if (charCode >= 0x21 && charCode <= 0x7e && token !== ';' && token !== '#') {
      return true;
    }
    return false;
  }

  // 2. Exact hex code matching (e.g. 0x1B, 0x01)
  if (/^0x[0-9a-fA-F]{1,4}$/i.test(token)) {
    return true;
  }

  // 3. Known 3DMigoto XInput tokens (e.g. XB_A)
  if (VALID_XINPUT_TOKENS.has(upperToken)) {
    return true;
  }

  // 4. Known VK_* name (with or without 'VK_' prefix)
  const canonicalName = upperToken.startsWith('VK_') ? upperToken.slice(3) : upperToken;
  if (VALID_VK_NAMES.has(canonicalName)) {
    return true;
  }

  return false;
}

/**
 * Validates a complete keybinding string (e.g. "ctrl no_alt F1" or "CTRL+[")
 * Returns null if valid, or an error message string if invalid.
 */
export function validateKeyBinding(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed) {
    return 'Keybinding cannot be empty.';
  }

  const tokens = tokenizeKeybind(trimmed);
  if (tokens.length === 0) {
    return 'Keybinding cannot be empty.';
  }

  // The very last token MUST be the actual key token (char, VK/XB name, hex)
  const keyToken = tokens[tokens.length - 1]!;
  if (!isValidKeyToken(keyToken)) {
    return `Invalid key token: "${keyToken}".`;
  }

  // If there are preceding tokens, they MUST be modifiers
  const modifierTokens = tokens.slice(0, -1);
  const seenModifiers = new Set<string>();

  for (const mod of modifierTokens) {
    const lowerMod = mod.toLowerCase();
    if (!MODIFIER_TOKENS.has(lowerMod)) {
      return `Invalid modifier: "${mod}".`;
    }
    if (seenModifiers.has(lowerMod)) {
      return `Duplicate modifier: "${mod}".`;
    }
    seenModifiers.add(lowerMod);
  }

  if (seenModifiers.has('no_modifiers') && seenModifiers.size > 1) {
    return 'Cannot combine "no_modifiers" with other modifiers.';
  }
  const hasCtrl = ['ctrl', 'control', 'lctrl', 'rctrl', 'lcontrol', 'rcontrol'].some((k) =>
    seenModifiers.has(k),
  );
  const hasAlt = ['alt', 'lalt', 'ralt', 'menu', 'lmenu', 'rmenu'].some((k) =>
    seenModifiers.has(k),
  );
  const hasShift = ['shift', 'lshift', 'rshift'].some((k) => seenModifiers.has(k));
  if (hasCtrl && seenModifiers.has('no_ctrl')) {
    return 'Conflicting modifiers: "ctrl" and "no_ctrl".';
  }
  if (hasAlt && seenModifiers.has('no_alt')) {
    return 'Conflicting modifiers: "alt" and "no_alt".';
  }
  if (hasShift && seenModifiers.has('no_shift')) {
    return 'Conflicting modifiers: "shift" and "no_shift".';
  }

  return null;
}
