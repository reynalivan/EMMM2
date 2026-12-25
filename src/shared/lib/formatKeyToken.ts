import { formatKeyTokenLabel, splitKeybindTokens } from './keybindLabels';

const COMPACT_VK_DISPLAY_MAP: Readonly<Record<string, string>> = {
  VK_UP: '↑',
  VK_DOWN: '↓',
  VK_LEFT: '←',
  VK_RIGHT: '→',
  VK_RETURN: '↵',
  VK_ESCAPE: 'ESC',
  VK_SPACE: 'Space',
  VK_TAB: 'Tab',
  VK_BACK: 'Backspace',
  VK_BACKSPACE: 'Backspace',
  VK_DELETE: 'Del',
  VK_INSERT: 'Ins',
  VK_HOME: 'Home',
  VK_END: 'End',
  VK_PRIOR: 'PgUp',
  VK_PGUP: 'PgUp',
  VK_NEXT: 'PgDn',
  VK_PGDN: 'PgDn',
  VK_ADD: 'Num+',
  VK_SUBTRACT: 'Num-',
  VK_MULTIPLY: 'Num*',
  VK_DIVIDE: 'Num/',
  VK_DECIMAL: 'Num.',
  VK_SHIFT: 'Shift',
  VK_LSHIFT: 'LShift',
  VK_RSHIFT: 'RShift',
  VK_CONTROL: 'Ctrl',
  VK_LCONTROL: 'LCtrl',
  VK_RCONTROL: 'RCtrl',
  VK_MENU: 'Alt',
  VK_LMENU: 'LAlt',
  VK_RMENU: 'RAlt',
  VK_CAPITAL: 'Caps',
  VK_CAPSLOCK: 'Caps',
};

/** Maps a single 3DMigoto/Win32 virtual-key token to a readable keycap label. */
export function formatSingleKeyToken(raw: string): string {
  const token = raw.trim();
  if (!token) return '';
  const upper = token.toUpperCase();
  const compact = COMPACT_VK_DISPLAY_MAP[upper];
  if (compact) return compact;
  if (upper.startsWith('VK_NUMPAD') && upper.length === 10) {
    return `Num${upper.slice(9)}`;
  }
  return formatKeyTokenLabel(token);
}

/** Splits a 3DMigoto binding string into readable keycap tokens, stripping `no_modifiers` noise. */
export function formatKeyTokens(binding: string | null | undefined): string[] {
  if (!binding) return [];
  const rawTokens = splitKeybindTokens(binding);
  const filtered = rawTokens.filter(
    (token) => !['no_modifiers', 'no_ctrl', 'no_alt', 'no_shift'].includes(token.toLowerCase()),
  );
  const source = filtered.length > 0 ? filtered : rawTokens;
  return source.map(formatSingleKeyToken).filter(Boolean);
}

/** Formats a 3DMigoto binding string as a compact humanized label. */
export function formatKeyDisplay(binding: string | null | undefined): string {
  return formatKeyTokens(binding).join(' + ');
}

const MODIFIER_DISPLAY_MAP: Readonly<Record<string, string>> = {
  CTRL: 'Ctrl',
  LCTRL: 'LCtrl',
  RCTRL: 'RCtrl',
  ALT: 'Alt',
  LALT: 'LAlt',
  RALT: 'RAlt',
  SHIFT: 'Shift',
  LSHIFT: 'LShift',
  RSHIFT: 'RShift',
};

/**
 * If `backBinding` adds modifier(s) to the exact same base key as `primaryBinding`
 * (e.g. `no_alt 6` + `alt 6`, `Z` + `shift Z`), returns only the extra modifier(s)
 * (e.g. `"Alt"`, `"Shift"`) so UIs avoid rendering duplicate keycaps.
 */
export function extractSameBaseBackModifier(
  primaryBinding: string | null | undefined,
  backBinding: string | null | undefined,
): string | null {
  const pTokens = formatKeyTokens(primaryBinding);
  const bTokens = formatKeyTokens(backBinding);
  if (pTokens.length === 0 || bTokens.length <= pTokens.length) return null;

  const pBase = pTokens[pTokens.length - 1]!.toUpperCase();
  const bBase = bTokens[bTokens.length - 1]!.toUpperCase();
  if (pBase !== bBase) return null;

  const pMods = pTokens.slice(0, -1).map((t) => t.toUpperCase());
  const bMods = bTokens.slice(0, -1);
  if (!pMods.every((pm) => bMods.some((bm) => bm.toUpperCase() === pm))) return null;

  const extra = bMods
    .filter((bm) => MODIFIER_DISPLAY_MAP[bm.toUpperCase()] && !pMods.includes(bm.toUpperCase()))
    .map((bm) => MODIFIER_DISPLAY_MAP[bm.toUpperCase()]!);
  return extra.length > 0 ? extra.join('+') : null;
}

/**
 * Returns a compact muted back-key hint for inline `/ <hint>` display:
 * `"Alt"` for same-base (`6` + `Alt+6`), or `"Shift + Z"` for different base keys.
 */
export function formatBackHintText(
  primaryBinding: string | null | undefined,
  backBinding: string | null | undefined,
): string | null {
  if (!backBinding?.trim()) return null;
  const sameBase = extractSameBaseBackModifier(primaryBinding, backBinding);
  if (sameBase) return sameBase;
  const tokens = formatKeyTokens(backBinding).map(
    (tok) => MODIFIER_DISPLAY_MAP[tok.toUpperCase()] ?? tok,
  );
  return tokens.join(' + ') || backBinding.trim();
}
