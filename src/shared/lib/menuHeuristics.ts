/**
 * Smart icon keyword normalization and `3:4` auto-column sizing heuristics.
 * Adapted from `XXMI-Menu-Maker`.
 */

const STRIP_PREFIXES = ['keyswap', 'keytoggle', 'keycycle', 'key', '$'];

/**
 * Splits camelCase / snake_case / kebab-case / whitespace labels into normalized
 * lowercase keywords, stripping trailing digits (e.g. `Hair2` -> `hair`, `Outfit_03` -> `outfit`).
 */
export function normalizeIconKeywords(raw: string): string[] {
  let cleaned = raw.trim().replace(/^\$/, '');
  if (!cleaned) return [];

  const lowerCleaned = cleaned.toLowerCase();
  for (const prefix of STRIP_PREFIXES) {
    if (lowerCleaned.startsWith(prefix) && cleaned.length > prefix.length) {
      cleaned = cleaned.slice(prefix.length);
      break;
    }
  }

  const parts = cleaned
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .split(/[_\-\s./\\]+/)
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);

  const seen = new Set<string>();
  const out: string[] = [];

  for (const part of parts) {
    let token = part;
    for (const prefix of STRIP_PREFIXES) {
      if (token.startsWith(prefix) && token.length > prefix.length) {
        token = token.slice(prefix.length);
      }
    }
    const base = token.replace(/\d+$/, '');
    const candidate = base.length >= 2 ? base : token;
    if (candidate && !/^\d+$/.test(candidate) && !seen.has(candidate)) {
      seen.add(candidate);
      out.push(candidate);
    }
  }

  return out;
}

/**
 * Computes the column count (`1..=8`) whose grid aspect ratio is closest to `3:4`.
 */
export function autoCols(activeCount: number, gap = 14): number {
  if (!Number.isFinite(activeCount) || activeCount <= 1) return 1;
  const safeGap = Math.max(0, Number.isFinite(gap) ? gap : 14);
  const pad = 16;
  const slot = 64;
  const titleH = 32;
  const targetRatio = 3 / 4;

  let best = 1;
  let bestDiff = Number.POSITIVE_INFINITY;
  const limit = Math.min(Math.floor(activeCount), 8);

  for (let c = 1; c <= limit; c++) {
    const r = Math.ceil(activeCount / c);
    const pw = pad * 2 + c * slot + (c - 1) * safeGap;
    const ph = pad * 2 + titleH + r * slot + (r - 1) * safeGap;
    const diff = Math.abs(pw / ph - targetRatio);
    if (diff < bestDiff) {
      bestDiff = diff;
      best = c;
    }
  }

  return best;
}

const DEFAULT_ICON_MAP: ReadonlyArray<readonly [readonly string[], string]> = [
  [['hair', 'bangs', 'ponytail', 'braid', 'wig'], 'scissors'],
  [['hat', 'crown', 'cap', 'helmet', 'horn', 'ear', 'head'], 'crown'],
  [['eye', 'glass', 'glasses', 'visor', 'mask', 'face', 'makeup'], 'eye'],
  [['coat', 'jacket', 'cloak', 'cape', 'shirt', 'top', 'dress', 'outfit', 'cloth'], 'shirt'],
  [['wing', 'feather'], 'feather'],
  [['weapon', 'sword', 'blade', 'staff', 'bow', 'gun'], 'swords'],
  [['glow', 'emissive', 'light', 'fx', 'aura', 'halo'], 'sparkles'],
  [['color', 'palette', 'hue', 'tint', 'dye'], 'palette'],
  [['lock', 'swaplock', 'freeze'], 'lock'],
  [['reset', 'default', 'restore'], 'rotate-ccw'],
];

/**
 * Picks a deterministic Lucide icon key from a slot label or variable name.
 */
export function suggestIconKey(labelOrVar: string): string {
  const keywords = normalizeIconKeywords(labelOrVar);
  for (const kw of keywords) {
    for (const [tokens, iconKey] of DEFAULT_ICON_MAP) {
      if (tokens.some((t) => kw === t || kw.includes(t))) {
        return iconKey;
      }
    }
  }
  return 'sliders-horizontal';
}
