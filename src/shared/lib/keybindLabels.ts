const SPECIAL_KEY_LABELS: Record<string, string> = {
  OEM_1: ';',
  OEM_PLUS: '=',
  OEM_COMMA: ',',
  OEM_MINUS: '-',
  OEM_PERIOD: '.',
  OEM_2: '/',
  OEM_3: '`',
  OEM_4: '[',
  OEM_5: '\\',
  OEM_6: ']',
  OEM_7: "'",
  PRIOR: 'Page Up',
  NEXT: 'Page Down',
  PGUP: 'Page Up',
  PGDN: 'Page Down',
  BACK: 'Backspace',
  BACKSPACE: 'Backspace',
  RETURN: 'Enter',
  ESCAPE: 'Esc',
  SPACE: 'Space',
  TAB: 'Tab',
  CAPITAL: 'Caps Lock',
  CAPSLOCK: 'Caps Lock',
  SNAPSHOT: 'Print Screen',
  PAUSE: 'Pause',
  HOME: 'Home',
  END: 'End',
  INSERT: 'Ins',
  DELETE: 'Del',
  LEFT: 'Left',
  RIGHT: 'Right',
  UP: 'Up',
  DOWN: 'Down',
  LBUTTON: 'Left Click',
  RBUTTON: 'Right Click',
  MBUTTON: 'Middle Click',
  XBUTTON1: 'Mouse 4',
  XBUTTON2: 'Mouse 5',
  XB_RIGHT_TRIGGER: 'RT',
  XB_LEFT_TRIGGER: 'LT',
  XB_RIGHT_SHOULDER: 'RB',
  XB_LEFT_SHOULDER: 'LB',
  XB_DPAD_UP: 'D-Up',
  XB_DPAD_DOWN: 'D-Down',
  XB_DPAD_LEFT: 'D-Left',
  XB_DPAD_RIGHT: 'D-Right',
  XB_LEFT_THUMB: 'L3',
  XB_RIGHT_THUMB: 'R3',
  XB_START: 'Start',
  XB_BACK: 'Back',
  XB_A: 'A',
  XB_B: 'B',
  XB_X: 'X',
  XB_Y: 'Y',
  MULTIPLY: 'Numpad *',
  ADD: 'Numpad +',
  SUBTRACT: 'Numpad -',
  DECIMAL: 'Numpad .',
  DIVIDE: 'Numpad /',
  NUMLOCK: 'Num Lock',
  SCROLL: 'Scroll Lock',
};

const MODIFIER_LABELS: Record<string, string> = {
  ctrl: 'Ctrl',
  control: 'Ctrl',
  lctrl: 'LCtrl',
  rctrl: 'RCtrl',
  lcontrol: 'LCtrl',
  rcontrol: 'RCtrl',
  alt: 'Alt',
  lalt: 'LAlt',
  ralt: 'RAlt',
  menu: 'Alt',
  lmenu: 'LAlt',
  rmenu: 'RAlt',
  shift: 'Shift',
  lshift: 'LShift',
  rshift: 'RShift',
  no_ctrl: 'no_ctrl',
  no_alt: 'no_alt',
  no_shift: 'no_shift',
  no_modifiers: 'no_modifiers',
};

export function splitKeybindTokens(value: string): string[] {
  const trimmed = value.trim();
  if (!trimmed) return [];
  const tokens: string[] = [];
  let current = '';
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i]!;
    if (/\s/.test(ch)) {
      if (current) {
        tokens.push(current);
        current = '';
      }
      continue;
    }
    if (ch === '+') {
      if (current) {
        tokens.push(current);
        current = '';
      } else if (i === trimmed.length - 1) {
        tokens.push('+');
      }
      continue;
    }
    current += ch;
  }
  if (current) tokens.push(current);
  return tokens;
}

const NO_MODIFIER_TOKENS = new Set(['no_ctrl', 'no_alt', 'no_shift', 'no_modifiers']);

const CANONICAL_MODIFIER_ALIASES: Record<string, string> = {
  ctrl: 'ctrl',
  control: 'ctrl',
  lctrl: 'lctrl',
  rctrl: 'rctrl',
  lcontrol: 'lctrl',
  rcontrol: 'rctrl',
  alt: 'alt',
  lalt: 'lalt',
  ralt: 'ralt',
  menu: 'alt',
  lmenu: 'lalt',
  rmenu: 'ralt',
  shift: 'shift',
  lshift: 'lshift',
  rshift: 'rshift',
  no_ctrl: 'no_ctrl',
  no_alt: 'no_alt',
  no_shift: 'no_shift',
  no_modifiers: 'no_modifiers',
};

/**
 * Canonicalizes a 3DMigoto keybind expression across FE conflict detectors:
 * normalizes modifier aliases, sorts modifiers, and strips leading `VK_` on the main key.
 */
export function canonicalize3dmigotoBinding(
  value: string | null | undefined,
  options?: { expandNoModifiers?: boolean; uppercaseJoin?: boolean },
): string {
  if (!value) return '';
  const tokens = splitKeybindTokens(value);
  if (tokens.length === 0) return '';

  const keyTokenRaw = tokens[tokens.length - 1]!.toUpperCase();
  const mainKey =
    keyTokenRaw.startsWith('VK_') && keyTokenRaw.length > 3 ? keyTokenRaw.slice(3) : keyTokenRaw;

  const mods = new Set<string>();
  for (const modRaw of tokens.slice(0, -1)) {
    const normalized = CANONICAL_MODIFIER_ALIASES[modRaw.toLowerCase()] ?? modRaw.toLowerCase();
    if (options?.expandNoModifiers && normalized === 'no_modifiers') {
      mods.add('no_ctrl');
      mods.add('no_alt');
      mods.add('no_shift');
    } else {
      mods.add(normalized);
    }
  }
  const sortedMods = [...mods].sort();

  if (options?.uppercaseJoin) {
    return [...sortedMods.map((mod) => mod.toUpperCase()), mainKey].join('+');
  }
  return [...sortedMods, mainKey].join(' ');
}

/**
 * Formats a single 3DMigoto key token (`VK_OEM_3`, `VK_PRIOR`, `VK_F1`, `[`)
 * into a human-friendly keycap label while preserving standard keys verbatim.
 */
export function formatKeyTokenLabel(token: string): string {
  const trimmed = token.trim();
  if (!trimmed) return '';
  const upper = trimmed.toUpperCase();
  const stripped = upper.startsWith('VK_') ? upper.slice(3) : upper;

  if (SPECIAL_KEY_LABELS[stripped]) {
    return SPECIAL_KEY_LABELS[stripped]!;
  }
  const numpadDigit = stripped.match(/^NUMPAD(\d)$/);
  if (numpadDigit) {
    return `Numpad ${numpadDigit[1]}`;
  }
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(stripped) && upper.startsWith('VK_')) {
    return stripped;
  }
  return trimmed;
}

/**
 * Formats a complete 3DMigoto binding string for display without altering
 * underlying `.ini` syntax on save. Strips noisy `no_modifiers` / `no_*` tokens by default.
 */
export function formatKeybindDisplay(
  rawValue: string,
  options?: { stripNoModifierNoise?: boolean },
): {
  display: string;
  raw: string;
  hasFriendlyHint: boolean;
} {
  const raw = rawValue.trim();
  if (!raw) {
    return { display: '', raw: '', hasFriendlyHint: false };
  }
  const tokens = splitKeybindTokens(raw);
  if (tokens.length === 0) {
    return { display: raw, raw, hasFriendlyHint: false };
  }
  const stripNoise = options?.stripNoModifierNoise ?? true;
  const mainToken = tokens[tokens.length - 1]!;
  const friendlyMain = formatKeyTokenLabel(mainToken);
  const modTokens = tokens.slice(0, -1);
  const keptModTokens = stripNoise
    ? modTokens.filter((mod) => !NO_MODIFIER_TOKENS.has(mod.toLowerCase()))
    : modTokens;
  const mods = keptModTokens.map((mod) => MODIFIER_LABELS[mod.toLowerCase()] ?? mod);
  const display = mods.length > 0 ? [...mods, friendlyMain].join(' ') : friendlyMain;
  const hasFriendlyHint = friendlyMain !== mainToken || keptModTokens.length < modTokens.length;

  return {
    display,
    raw,
    hasFriendlyHint,
  };
}

const OS_SHORTCUT_MODIFIERS = new Set(['Control', 'Shift', 'Alt', 'Meta', 'OS']);

const OS_SHORTCUT_PUNCTUATION_MAP: Record<string, string> = {
  BracketLeft: 'BracketLeft',
  BracketRight: 'BracketRight',
  Equal: 'Equal',
  Semicolon: 'Semicolon',
  Minus: 'Minus',
  Period: 'Period',
  Comma: 'Comma',
  Slash: 'Slash',
  Backslash: 'Backslash',
  Backquote: 'Backquote',
  Quote: 'Quote',
};

/**
 * Formats a browser `KeyboardEvent`-like object into an OS global shortcut string (`Ctrl+F5`, `Alt+W`),
 * or returns `null` if only modifier keys / navigation keys (`Tab`, `Escape`, plain `Backspace`) were pressed.
 */
export function formatOsShortcutFromKeyEvent(event: {
  key: string;
  code?: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}): string | null {
  if (OS_SHORTCUT_MODIFIERS.has(event.key)) return null;
  if (event.key === 'Tab' || event.key === 'Escape') return null;
  if (event.key === 'Backspace' && !event.ctrlKey && !event.shiftKey && !event.altKey) {
    return null;
  }
  const parts: string[] = [];
  if (event.ctrlKey) parts.push('Ctrl');
  if (event.shiftKey) parts.push('Shift');
  if (event.altKey) parts.push('Alt');
  const codeOverride = event.code ? OS_SHORTCUT_PUNCTUATION_MAP[event.code] : undefined;
  const rawKey = codeOverride ?? (event.key.length === 1 ? event.key.toUpperCase() : event.key);
  const normalizedKey =
    rawKey === ' ' ? 'Space' : rawKey.startsWith('Arrow') ? rawKey.slice(5) : rawKey;
  parts.push(normalizedKey);
  return parts.join('+');
}
