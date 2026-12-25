const BLOCKED_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]', '::1']);
const IMAGE_PATH_EXT_RE = /\.(?:png|jpe?g|webp|gif|avif)(?:$|\?)/i;

/**
 * Validate whether clipboard text is an HTTPS image URL safe to hand to backend SSRF-pinned fetch.
 */
export function extractSafeHttpsImageUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 2048 || /\s/.test(trimmed)) {
    return null;
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== 'https:' || parsed.username || parsed.password) {
    return null;
  }
  const host = parsed.hostname.toLowerCase();
  if (!host || BLOCKED_HOSTS.has(host) || host.endsWith('.local') || host.endsWith('.localhost')) {
    return null;
  }
  // Require recognizable image path OR GameBanana screenshot CDN host so arbitrary webpage URLs
  // pasted elsewhere don't hijack preview paste.
  const isGbMedia = host === 'images.gamebanana.com' || host.endsWith('.gamebanana.com');
  if (!isGbMedia && !IMAGE_PATH_EXT_RE.test(`${parsed.pathname}${parsed.search}`)) {
    return null;
  }
  return parsed.toString();
}

export async function readClipboardImageUrl(): Promise<string | null> {
  if (!navigator.clipboard?.readText) return null;
  try {
    const text = await navigator.clipboard.readText();
    return extractSafeHttpsImageUrl(text);
  } catch {
    return null;
  }
}
