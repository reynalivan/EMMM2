const GAMEBANANA_HOSTS = new Set(['gamebanana.com', 'www.gamebanana.com']);
const GAMEBANANA_PATH_RE = /^\/(?:mods|m)\/(\d+)(?:[/?#].*)?$/i;
const NUMERIC_ID_RE = /^\d+$/;

/**
 * Strictly parse a GameBanana mod URL (`https://gamebanana.com/mods/<id>`,
 * `https://gamebanana.com/m/<id>`) or bare positive integer ID.
 * Mirrors Rust `discover::domain::parse_gamebanana_mod_url`.
 */
export function parseGameBananaModUrl(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

  if (NUMERIC_ID_RE.test(trimmed)) {
    const parsed = Number(trimmed);
    return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
  }

  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }

  if (url.protocol !== 'https:') return null;
  if (url.username || url.password) return null;

  const host = url.hostname.toLowerCase();
  if (!GAMEBANANA_HOSTS.has(host)) return null;

  const match = url.pathname.match(GAMEBANANA_PATH_RE);
  if (!match) return null;

  const parsed = Number(match[1]);
  return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
}

export function buildCanonicalGameBananaModUrl(modId: number): string {
  return `https://gamebanana.com/mods/${modId}`;
}

/**
 * Accept explicit GameBanana mod URLs (`https://gamebanana.com/mods/<id>`,
 * `gamebanana.com/mods/<id>`) or hash-prefixed mod IDs (`#528562`).
 * Plain numbers like `"2026"` remain normal text searches.
 */
export function parseExplicitGameBananaModUrl(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

  const hashMatch = /^#(\d+)$/.exec(trimmed);
  if (hashMatch) {
    const parsed = Number(hashMatch[1]);
    return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
  }

  const candidate = /^(?:www\.)?gamebanana\.com\/(?:mods|m)\//i.test(trimmed)
    ? `https://${trimmed}`
    : trimmed;
  if (!/^https:\/\//i.test(candidate)) return null;
  return parseGameBananaModUrl(candidate);
}
