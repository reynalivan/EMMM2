import { describe, expect, it, beforeEach } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { applyRuntimeEffects } from './applyOptimisticEffects';
import {
  buildPathInvalidationDescriptor,
  buildPathRewriteDescriptor,
  buildQueryInvalidationDescriptor,
  buildQueryRemovalDescriptor,
} from './descriptorBuilders';
import { mergeRuntimeEffectDescriptors } from './descriptor';
import { useAppStore } from '@/app/store';
import { thumbnailKeys } from '@/entities/mod';
import { detailsKeys } from '@/entities/mod';

describe('applyRuntimeEffects', () => {
  let queryClient: QueryClient;

  beforeEach(() => {
    queryClient = new QueryClient();
    queryClient.clear();
    useAppStore.setState({
      selectedObjectFolderPath: 'ALBEDO',
      explorerSubPath: 'ALBEDO/Variants',
      currentPath: ['ALBEDO', 'Variants'],
      selectedModPath: 'E:/Mods/ALBEDO/Variants/mod.ini',
    });
  });

  it('rewrites runtime selection paths', () => {
    applyRuntimeEffects(
      queryClient,
      buildPathRewriteDescriptor('E:/Mods/ALBEDO/Variants', 'E:/Mods/ALBEDO/Presets', []),
    );

    const state = useAppStore.getState();
    expect(state.explorerSubPath).toBe('ALBEDO/Presets');
    expect(state.currentPath).toEqual(['ALBEDO', 'Presets']);
    expect(state.selectedModPath).toBe('E:/Mods/ALBEDO/Presets/mod.ini');
  });

  it('replaces grid selection preserving the original separator style', () => {
    useAppStore.setState({
      gridSelection: new Set(['E:\\Mods\\ALBEDO\\Variant']),
      selectedModPath: 'E:\\Mods\\ALBEDO\\Variant',
    });

    useAppStore
      .getState()
      .replaceGridSelections([
        { oldPath: 'E:/Mods/ALBEDO/Variant', newPath: 'E:/Mods/ALBEDO/DISABLED Variant' },
      ]);

    // Selections are matched by exact string against backend paths
    // (backslashed on Windows), so the rewrite keeps the caller's separators.
    const state = useAppStore.getState();
    expect(state.gridSelection.has('E:\\Mods\\ALBEDO\\DISABLED Variant')).toBe(true);
    expect(state.gridSelection.has('E:\\Mods\\ALBEDO\\Variant')).toBe(false);
    expect(state.selectedModPath).toBe('E:\\Mods\\ALBEDO\\DISABLED Variant');
  });

  it('removes thumbnail queries and invalidates detail queries from descriptor effects', () => {
    const thumbnailKey = thumbnailKeys.folder('E:/Mods/ALBEDO');
    const previewKey = detailsKeys.previewImages('E:/Mods/ALBEDO');
    queryClient.setQueryData(thumbnailKey, 'thumb');
    queryClient.setQueryData(previewKey, ['preview.png']);

    applyRuntimeEffects(
      queryClient,
      mergeRuntimeEffectDescriptors(
        buildQueryRemovalDescriptor([thumbnailKey], []),
        buildQueryInvalidationDescriptor([previewKey], []),
      ),
    );

    expect(queryClient.getQueryData(thumbnailKey)).toBeUndefined();
    expect(queryClient.getQueryState(previewKey)?.isInvalidated).toBe(true);
  });

  it('clears stale runtime selection when a path is invalidated', () => {
    applyRuntimeEffects(
      queryClient,
      buildPathInvalidationDescriptor('E:/Mods/ALBEDO/Variants', []),
    );

    const state = useAppStore.getState();
    expect(state.selectedModPath).toBeNull();
    expect(state.explorerSubPath).toBe('ALBEDO/Variants');
    expect(state.currentPath).toEqual(['ALBEDO', 'Variants']);
  });

  it('migrates cached thumbnail queries on path rewrite without overwriting existing collision targets', () => {
    const oldKey = thumbnailKeys.folder('E:/Mods/ALBEDO/DISABLED Variant', 'game-1');
    const newKey = thumbnailKeys.folder('E:/Mods/ALBEDO/Variant', 'game-1');
    queryClient.setQueryData(oldKey, 'asset://localhost/thumb.webp');

    applyRuntimeEffects(
      queryClient,
      buildPathRewriteDescriptor(
        'E:/Mods/ALBEDO/DISABLED Variant',
        'E:/Mods/ALBEDO/Variant',
        [],
      ),
    );

    expect(queryClient.getQueryData(newKey)).toBe('asset://localhost/thumb.webp');
    expect(queryClient.getQueryData(oldKey)).toBeUndefined();

    // Existing target entry must not be overwritten on collision
    queryClient.setQueryData(newKey, 'asset://localhost/existing.webp');
    queryClient.setQueryData(oldKey, 'asset://localhost/other.webp');
    applyRuntimeEffects(
      queryClient,
      buildPathRewriteDescriptor(
        'E:/Mods/ALBEDO/DISABLED Variant',
        'E:/Mods/ALBEDO/Variant',
        [],
      ),
    );
    expect(queryClient.getQueryData(newKey)).toBe('asset://localhost/existing.webp');
    expect(queryClient.getQueryData(oldKey)).toBeUndefined();
  });
});
