import { describe, expect, it } from 'vitest';
import {
  browserAddressParts,
  extractGameBananaItemId,
  findExistingDownloadStatus,
  isAllowedBrowserScheme,
  isSafeFaviconUrl,
  normalizeBrowserUrl,
  tabDisplayLabel,
} from './browserUrl';

describe('normalizeBrowserUrl', () => {
  it('keeps http and explicit non-web schemes without rewriting them into https', () => {
    expect(normalizeBrowserUrl('  https://gamebanana.com  ')).toBe('https://gamebanana.com');
    expect(normalizeBrowserUrl('http://localhost:1420')).toBe('http://localhost:1420');
    expect(normalizeBrowserUrl('about:blank')).toBe('about:blank');
    expect(normalizeBrowserUrl('javascript:alert(1)')).toBe('javascript:alert(1)');
    expect(normalizeBrowserUrl('file:///C:/Mods/test.zip')).toBe('file:///C:/Mods/test.zip');
  });

  it('keeps host:port inputs bare so localhost receives https://', () => {
    expect(normalizeBrowserUrl('localhost:1420')).toBe('https://localhost:1420');
  });

  it('prefixes https for bare hosts', () => {
    expect(normalizeBrowserUrl('gamebanana.com')).toBe('https://gamebanana.com');
    expect(normalizeBrowserUrl(' www.google.com ')).toBe('https://www.google.com');
  });

  it.each(['HTTP://', 'HTTPS://', 'hTtP://', 'HtTpS://'])(
    'preserves an existing %s scheme and the intended host',
    (scheme) => {
      const url = `${scheme}Example.com/CaseSensitivePath?Key=Value#Section`;
      const normalized = normalizeBrowserUrl(` ${url} `);
      expect(normalized).toBe(url);
      expect(new URL(normalized).hostname).toBe('example.com');
    },
  );

  it('recognizes mixed-case about schemes', () => {
    expect(normalizeBrowserUrl(' ABOUT:blank ')).toBe('ABOUT:blank');
  });

  it('prefixes hosts that merely begin with http', () => {
    expect(normalizeBrowserUrl('http-example.com')).toBe('https://http-example.com');
  });
});

describe('isAllowedBrowserScheme', () => {
  it('allows valid http and https URLs and rejects unsafe/non-web schemes', () => {
    expect(isAllowedBrowserScheme('https://gamebanana.com/mods')).toBe(true);
    expect(isAllowedBrowserScheme('http://localhost:1420')).toBe(true);
    expect(isAllowedBrowserScheme('about:blank')).toBe(false);
    expect(isAllowedBrowserScheme('javascript:alert(1)')).toBe(false);
    expect(isAllowedBrowserScheme('data:text/html,hi')).toBe(false);
    expect(isAllowedBrowserScheme('file:///C:/Windows/System32')).toBe(false);
    expect(isAllowedBrowserScheme('not a url')).toBe(false);
  });
});

describe('extractGameBananaItemId and findExistingDownloadStatus', () => {
  it('extracts GameBanana item IDs across mod/skin routes and ignores other hosts', () => {
    expect(extractGameBananaItemId('https://gamebanana.com/mods/528562#files')).toBe(528562);
    expect(extractGameBananaItemId('https://gamebanana.com/skins/12345')).toBe(12345);
    expect(extractGameBananaItemId('https://nexusmods.com/mods/528562')).toBeNull();
  });

  it('detects imported or finished status for the active tab page', () => {
    const base = {
      id: '1',
      game_id: 'g1',
      session_id: null,
      filename: 'mod.zip',
      file_path: null,
      source_url: 'https://cdn.example/mod.zip',
      bytes_total: 100,
      bytes_received: 100,
      error_msg: null,
      can_resume: false,
      tab_label: null,
      queue_order: 1,
      started_at: '2026-12-18T00:00:00Z',
      finished_at: '2026-12-18T00:01:00Z',
      gamebanana_item_id: 528562,
    };
    expect(
      findExistingDownloadStatus('https://gamebanana.com/mods/528562', [
        { ...base, status: 'finished' },
        { ...base, id: '2', status: 'imported' },
      ]),
    ).toBe('imported');
    expect(
      findExistingDownloadStatus('https://gamebanana.com/mods/528562', [
        { ...base, status: 'finished' },
      ]),
    ).toBe('finished');
    expect(
      findExistingDownloadStatus('https://gamebanana.com/mods/528562', [
        { ...base, status: 'finished', file_missing: true },
      ]),
    ).toBeNull();
    expect(
      findExistingDownloadStatus('https://gamebanana.com/mods/999', [base as never]),
    ).toBeNull();
  });
});

describe('tabDisplayLabel', () => {
  it('prefers a real page title', () => {
    expect(tabDisplayLabel({ id: 'a', url: 'https://gamebanana.com/mods', title: 'Mods' })).toBe(
      'Mods',
    );
  });

  it('falls back to the hostname while the title is still a placeholder', () => {
    expect(
      tabDisplayLabel({ id: 'a', url: 'https://gamebanana.com/mods', title: 'Loading...' }),
    ).toBe('gamebanana.com');
    expect(tabDisplayLabel({ id: 'a', url: 'https://www.google.com/', title: '' })).toBe(
      'www.google.com',
    );
  });

  it('keeps the last known document title when a URL lifecycle event has no title', () => {
    const currentTab = { id: 'a', url: 'https://gamebanana.com/mods', title: 'Mods' };
    const lifecycleUpdate: { url: string; title?: string } = {
      url: 'https://gamebanana.com/mods/new',
    };
    const updatedTab = {
      ...currentTab,
      url: lifecycleUpdate.url,
      ...(lifecycleUpdate.title?.trim() ? { title: lifecycleUpdate.title } : {}),
    };

    expect(tabDisplayLabel(updatedTab)).toBe('Mods');
  });

  it('returns null when there is nothing to show', () => {
    expect(tabDisplayLabel({ id: 'a', url: '', title: '' })).toBeNull();
  });

  it('falls back to the raw url string when tab.url is malformed', () => {
    expect(tabDisplayLabel({ id: 'a', url: 'not a valid url', title: 'Loading...' })).toBe(
      'not a valid url',
    );
  });
});

describe('browserAddressParts', () => {
  it('gives the host priority over the path, query, and fragment', () => {
    expect(browserAddressParts('https://gamebanana.com/mods/123?sort=recent#files')).toEqual({
      host: 'gamebanana.com',
      suffix: '/mods/123?sort=recent#files',
    });
  });

  it('does not format non-web addresses as a trusted host', () => {
    expect(browserAddressParts('about:blank')).toBeNull();
    expect(browserAddressParts('not a url')).toBeNull();
  });
});

describe('isSafeFaviconUrl', () => {
  it('allows http/https and raster data image URIs only', () => {
    expect(isSafeFaviconUrl('https://gamebanana.com/favicon.ico')).toBe(true);
    expect(isSafeFaviconUrl('data:image/png;base64,AAAA')).toBe(true);
    expect(isSafeFaviconUrl('data:image/svg+xml;base64,AAAA')).toBe(false);
    expect(isSafeFaviconUrl('file:///C:/evil.ico')).toBe(false);
    expect(isSafeFaviconUrl('asset://localhost/icon.png')).toBe(false);
    expect(isSafeFaviconUrl('javascript:alert(1)')).toBe(false);
  });
});
