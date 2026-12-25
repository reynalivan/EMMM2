import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { useBatchCropSelection } from './useBatchCropSelection';

const mocks = vi.hoisted(() => ({
  getModThumbnail: vi.fn(),
  updateModInfo: vi.fn(),
  toastInfo: vi.fn(),
  toastSuccess: vi.fn(),
  toastWarning: vi.fn(),
  publishQueryScopes: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    getModThumbnail: (...args: unknown[]) => mocks.getModThumbnail(...args),
    updateModInfo: (...args: unknown[]) => mocks.updateModInfo(...args),
  },
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryScopes: (...args: unknown[]) => mocks.publishQueryScopes(...args),
}));

vi.mock('@/shared/lib/utils', () => ({
  getFileUrl: (path: string) => `asset://${path}`,
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    info: (...args: unknown[]) => mocks.toastInfo(...args),
    success: (...args: unknown[]) => mocks.toastSuccess(...args),
    warning: (...args: unknown[]) => mocks.toastWarning(...args),
  },
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (_key: string, fallback?: string | { defaultValue?: string }) =>
      typeof fallback === 'string' ? fallback : (fallback?.defaultValue ?? _key),
  }),
}));

function makeFolder(overrides: Partial<WorkspaceExplorerNode> = {}): WorkspaceExplorerNode {
  return {
    path: 'Mods/Ayaka',
    name: 'Ayaka',
    display_name: 'Ayaka',
    folder_name: 'Ayaka',
    is_directory: true,
    is_safe: true,
    is_safety_classified: true,
    contains_unsafe_mods: false,
    display_mode: 'mod_pack',
    conflict_group_id: null,
    thumbnail_crop: null,
    ...overrides,
  } as WorkspaceExplorerNode;
}

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}

describe('useBatchCropSelection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('excludes unsafe mods under Safe Mode and toasts when none remain', async () => {
    const { result } = renderHook(
      () => useBatchCropSelection({ activeGameId: 'g1', safeModeActive: true }),
      { wrapper },
    );

    await act(async () => {
      await result.current.openForFolders([
        makeFolder({ path: 'Mods/Unsafe', is_safe: false }),
        makeFolder({ path: 'Mods/Unclassified', is_safety_classified: false }),
      ]);
    });

    expect(mocks.getModThumbnail).not.toHaveBeenCalled();
    expect(result.current.open).toBe(false);
    expect(mocks.toastInfo).toHaveBeenCalledOnce();
  });

  it('continues updating other mods on partial failure and invalidates scopes once', async () => {
    mocks.updateModInfo.mockResolvedValueOnce({}).mockRejectedValueOnce(new Error('disk locked'));

    const { result } = renderHook(
      () => useBatchCropSelection({ activeGameId: 'g1', safeModeActive: false }),
      { wrapper },
    );

    await act(async () => {
      await result.current.apply([
        { id: 'Mods/A', status: 'adjusted', crop: { x: 0.4, y: 0.3, scale: 1.2 } },
        { id: 'Mods/B', status: 'adjusted', crop: { x: 0.5, y: 0.5, scale: 1.0 } },
        { id: 'Mods/C', status: 'skipped', crop: { x: 0.5, y: 0.5, scale: 1.0 } },
      ]);
    });

    expect(mocks.updateModInfo).toHaveBeenCalledTimes(2);
    expect(mocks.publishQueryScopes).toHaveBeenCalledOnce();
    expect(mocks.toastWarning).toHaveBeenCalledOnce();
  });
});
