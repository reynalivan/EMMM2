import { beforeEach, describe, expect, it, vi } from 'vitest';
import { isSafeExternalHttpUrl, openSafeExternalUrl } from './externalUrl';

const mockOpen = vi.fn();
const mockToastError = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserOpenExternally: (...args: unknown[]) => mockOpen(...args),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    error: (...args: unknown[]) => mockToastError(...args),
  },
}));

describe('externalUrl', () => {
  beforeEach(() => {
    mockOpen.mockReset();
    mockToastError.mockReset();
  });

  it('allows valid http and https URLs without userinfo', () => {
    expect(isSafeExternalHttpUrl('https://gamebanana.com/mods/123')).toBe(true);
    expect(isSafeExternalHttpUrl(' http://example.com ')).toBe(true);
  });

  it('rejects unsafe schemes, invalid URLs, and embedded userinfo', () => {
    expect(isSafeExternalHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeExternalHttpUrl('file:///C:/Windows/win.ini')).toBe(false);
    expect(isSafeExternalHttpUrl('https://user:pass@example.com')).toBe(false);
    expect(isSafeExternalHttpUrl('https://user@example.com')).toBe(false);
    expect(isSafeExternalHttpUrl('not a url')).toBe(false);
  });

  it('returns false without invoking IPC for rejected URLs', async () => {
    await expect(openSafeExternalUrl('javascript:alert(1)')).resolves.toBe(false);
    expect(mockOpen).not.toHaveBeenCalled();
  });

  it('toasts and returns false when IPC fails', async () => {
    mockOpen.mockRejectedValueOnce(new Error('Shell failed'));
    await expect(openSafeExternalUrl('https://example.com')).resolves.toBe(false);
    expect(mockToastError).toHaveBeenCalledWith('Shell failed');
  });
});
