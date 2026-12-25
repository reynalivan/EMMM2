import type { BrowserTab } from '@/entities/browser';
import type { BrowserDownloadItem } from '../types';

const LOADING_TITLE = 'Loading...';

export interface BrowserAddressParts {
  host: string;
  suffix: string;
}

const NON_WEB_SCHEME_RE = /^(about|javascript|data|file|vbscript|blob|mailto|tel|ftp):/i;

/** Trim user input and prefix https:// only when the input omits an explicit scheme. */
export function normalizeBrowserUrl(input: string): string {
  const trimmed = input.trim();
  if (/^https?:\/\//i.test(trimmed) || NON_WEB_SCHEME_RE.test(trimmed)) {
    return trimmed;
  }
  return `https://${trimmed}`;
}

const SAFE_DATA_FAVICON_RE =
  /^data:image\/(?:png|jpeg|jpg|webp|gif|x-icon|vnd\.microsoft\.icon);base64,[a-z0-9+/=]+$/i;

/** Allows only http/https URLs or non-SVG raster data URIs for browser tab favicons. */
export function isSafeFaviconUrl(url: string): boolean {
  const trimmed = url.trim();
  if (!trimmed) return false;
  if (SAFE_DATA_FAVICON_RE.test(trimmed)) return true;
  return isAllowedBrowserScheme(trimmed);
}

/** Matches backend `validate_http_url`: only http:// and https:// with a host are navigable. */
export function isAllowedBrowserScheme(url: string): boolean {
  try {
    const parsed = new URL(url);
    return (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') && Boolean(parsed.hostname)
    );
  } catch {
    return false;
  }
}

/**
 * Split a navigable address into the identity users need to verify and the
 * lower-priority route detail. Keeping this as data (rather than styling an
 * input's value) lets the address field stay fully editable on focus.
 */
export function browserAddressParts(input: string): BrowserAddressParts | null {
  try {
    const parsed = new URL(input);
    if (!parsed.host) return null;

    return {
      host: parsed.host,
      suffix: `${parsed.pathname}${parsed.search}${parsed.hash}`,
    };
  } catch {
    return null;
  }
}

export function extractGameBananaItemId(url: string): number | null {
  try {
    const parsed = new URL(url);
    const host = parsed.hostname.toLowerCase();
    if (host !== 'gamebanana.com' && !host.endsWith('.gamebanana.com')) {
      return null;
    }
    const match = parsed.pathname.match(
      /^\/(?:mods|skins|sounds|maps|tools|guis|scripts|wip|sprays|models|textures|effects)\/(\d+)/i,
    );
    return match ? Number(match[1]) : null;
  } catch {
    return null;
  }
}

export function findExistingDownloadStatus(
  activeTabUrl: string | null,
  downloads: ReadonlyArray<BrowserDownloadItem>,
): 'imported' | 'finished' | null {
  if (!activeTabUrl) return null;
  const gbId = extractGameBananaItemId(activeTabUrl);
  let hasFinished = false;

  for (const item of downloads) {
    if (item.status !== 'imported' && (item.status !== 'finished' || item.file_missing)) continue;
    const matchesItem =
      (gbId !== null && item.gamebanana_item_id === gbId) || item.source_url === activeTabUrl;
    if (!matchesItem) continue;
    if (item.status === 'imported') return 'imported';
    hasFinished = true;
  }

  return hasFinished ? 'finished' : null;
}

/**
 * Label shown on a tab button: the page title once known, otherwise the host.
 * Returns null when neither is available so the caller can fall back to a
 * translated placeholder.
 */
export function tabDisplayLabel(tab: BrowserTab): string | null {
  if (tab.title && tab.title !== LOADING_TITLE) {
    return tab.title;
  }
  if (tab.url) {
    try {
      return new URL(tab.url).hostname || tab.url;
    } catch {
      return tab.url;
    }
  }
  return null;
}
