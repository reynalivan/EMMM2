export type ControllerStyle = 'xbox' | 'playstation' | 'switch' | 'steam_deck';
export type InputGlyphStyle = ControllerStyle | 'keyboard';

export interface InputGlyphDescriptor {
  label: string;
  ariaLabel: string;
  kind: 'button' | 'bumper' | 'dpad' | 'key';
  accentClass?: string;
}

const CONTROLLER_LABELS: Record<ControllerStyle, Record<string, string>> = {
  xbox: {
    a: 'A',
    b: 'B',
    x: 'X',
    y: 'Y',
    lb: 'LB',
    rb: 'RB',
    start: 'Menu',
    back: 'View',
    dpad_up: 'D-Up',
    dpad_down: 'D-Down',
    dpad_left: 'D-Left',
    dpad_right: 'D-Right',
  },
  playstation: {
    a: '×',
    b: '○',
    x: '□',
    y: '△',
    lb: 'L1',
    rb: 'R1',
    start: 'Opt',
    back: 'Share',
    dpad_up: '↑',
    dpad_down: '↓',
    dpad_left: '←',
    dpad_right: '→',
  },
  switch: {
    a: 'A',
    b: 'B',
    x: 'X',
    y: 'Y',
    lb: 'L',
    rb: 'R',
    start: '+',
    back: '−',
    dpad_up: '↑',
    dpad_down: '↓',
    dpad_left: '←',
    dpad_right: '→',
  },
  steam_deck: {
    a: 'A',
    b: 'B',
    x: 'X',
    y: 'Y',
    lb: 'L1',
    rb: 'R1',
    start: 'Menu',
    back: 'View',
    dpad_up: '↑',
    dpad_down: '↓',
    dpad_left: '←',
    dpad_right: '→',
  },
};

function normalizeButtonToken(raw: string): string | null {
  const token = raw.trim().toLowerCase();
  if (!token) return null;
  if (token === 'a' || token === 'cross') return 'a';
  if (token === 'b' || token === 'circle') return 'b';
  if (token === 'x' || token === 'square') return 'x';
  if (token === 'y' || token === 'triangle') return 'y';
  if (token === 'lb' || token === 'l1' || token === 'left_shoulder') return 'lb';
  if (token === 'rb' || token === 'r1' || token === 'right_shoulder') return 'rb';
  if (token === 'start' || token === 'menu') return 'start';
  if (token === 'back' || token === 'view' || token === 'select') return 'back';
  if (token === 'up' || token === 'dpad_up' || token === 'dpadup') return 'dpad_up';
  if (token === 'down' || token === 'dpad_down' || token === 'dpaddown') return 'dpad_down';
  if (token === 'left' || token === 'dpad_left' || token === 'dpadleft') return 'dpad_left';
  if (token === 'right' || token === 'dpad_right' || token === 'dpadright') return 'dpad_right';
  return null;
}

export function resolveInputGlyph(
  token: string,
  style: InputGlyphStyle = 'xbox',
): InputGlyphDescriptor {
  if (style === 'keyboard') {
    const clean = token.trim().toUpperCase() || '?';
    return { label: clean, ariaLabel: `Key ${clean}`, kind: 'key' };
  }
  const normalized = normalizeButtonToken(token);
  if (!normalized) {
    const clean = token.trim().toUpperCase() || '?';
    return { label: clean, ariaLabel: `Key ${clean}`, kind: 'key' };
  }
  const label = CONTROLLER_LABELS[style][normalized] ?? normalized.toUpperCase();
  if (normalized === 'lb' || normalized === 'rb') {
    return { label, ariaLabel: `Shoulder ${label}`, kind: 'bumper' };
  }
  if (normalized.startsWith('dpad_')) {
    return { label, ariaLabel: `D-Pad ${label}`, kind: 'dpad' };
  }
  const accentClass =
    normalized === 'a'
      ? 'border-success/40 text-success'
      : normalized === 'b'
        ? 'border-error/40 text-error'
        : normalized === 'x'
          ? 'border-info/40 text-info'
          : normalized === 'y'
            ? 'border-warning/40 text-warning'
            : undefined;
  return { label, ariaLabel: `Button ${label}`, kind: 'button', accentClass };
}

export function splitInputChord(chord: string): string[] {
  return chord
    .split('+')
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}
