import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { commands } from '@/shared/api/tauri/bindings';
import type { StudioVariantsManifest } from '@/shared/api/tauri/bindings.gen';
import { useVariantsController } from './useVariantsController';

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    studioVariantsList: vi.fn(),
    studioVariantUpsert: vi.fn(),
    studioVariantDelete: vi.fn(),
    studioVariantSetHotkeys: vi.fn(),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
}));

function makeManifest(variantId: string, name: string): StudioVariantsManifest {
  return {
    cycle_key: 'ctrl alt v',
    cycle_back: 'ctrl alt shift v',
    variants: [
      {
        id: variantId,
        name,
        glossy_params: {
          preset: 'level_3',
          scope: 'auto_skin',
          preserve_shadows: true,
          grainy: false,
          red_intensity: 190,
          blue_sharpness: 90,
          grain_spread: 24,
          generate_mipmaps: true,
        },
        body_params: null,
        target_paths: ['BodyLightMap.dds'],
        body_paths: [],
        styled_files: {},
      },
    ],
  };
}

describe('useVariantsController', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('ignores stale reload responses when folderPath changes concurrently', async () => {
    let resolveFirst!: (value: StudioVariantsManifest) => void;
    let resolveSecond!: (value: StudioVariantsManifest) => void;

    vi.mocked(commands.studioVariantsList)
      .mockImplementationOnce(
        () =>
          new Promise<StudioVariantsManifest>((resolve) => {
            resolveFirst = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<StudioVariantsManifest>((resolve) => {
            resolveSecond = resolve;
          }),
      );

    const { result, rerender } = renderHook(
      ({ open, folderPath }: { open: boolean; folderPath: string }) =>
        useVariantsController({
          open,
          gameId: 'gi-1',
          folderPath,
          t: (k) => k,
        }),
      { initialProps: { open: true, folderPath: 'C:/mods/First' } },
    );

    // Switch to a second folder before the first request finishes.
    rerender({ open: true, folderPath: 'C:/mods/Second' });

    await act(async () => {
      resolveSecond(makeManifest('v-second', 'Second Variant'));
      await Promise.resolve();
    });
    expect((result.current.manifest.variants ?? []).map((v) => v.id)).toEqual(['v-second']);

    // First (stale) request resolves late and MUST NOT overwrite second mod's manifest.
    await act(async () => {
      resolveFirst(makeManifest('v-first', 'Stale First Variant'));
      await Promise.resolve();
    });
    expect((result.current.manifest.variants ?? []).map((v) => v.id)).toEqual(['v-second']);
  });

  it('resets manifest to empty and activeVariantId to null when closed', async () => {
    vi.mocked(commands.studioVariantsList).mockResolvedValue(makeManifest('v-1', 'Summer'));

    const { result, rerender } = renderHook(
      ({ open }: { open: boolean }) =>
        useVariantsController({
          open,
          gameId: 'gi-1',
          folderPath: 'C:/mods/Amber',
          t: (k) => k,
        }),
      { initialProps: { open: true } },
    );

    await waitFor(() => {
      expect(result.current.manifest.variants).toHaveLength(1);
    });

    act(() => {
      result.current.setActiveVariantId('v-1');
    });
    expect(result.current.activeVariantId).toBe('v-1');

    rerender({ open: false });

    expect(result.current.manifest.variants).toEqual([]);
    expect(result.current.activeVariantId).toBeNull();
  });
});
