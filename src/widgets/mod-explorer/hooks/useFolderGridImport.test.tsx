import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DragPosition } from '@/shared/lib/hooks/useFileDrop';
import { useFolderGridImport, isSingleCoverImagePath } from './useFolderGridImport';

const mocks = vi.hoisted(() => ({
  objects: vi.fn(),
  openWizard: vi.fn(),
  updateThumbnail: vi.fn(),
  importPreviewUrl: vi.fn(),
  invalidateQueries: vi.fn(),
  drop: null as null | ((paths: string[], position: DragPosition) => void),
}));
vi.mock('@tauri-apps/api/path', () => ({ join: async (...parts: string[]) => parts.join('/') }));
vi.mock('@tanstack/react-query', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tanstack/react-query')>()),
  useQueryClient: () => ({ invalidateQueries: mocks.invalidateQueries }),
}));
vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getObjectsCmd: mocks.objects,
    importModPreviewFromUrl: mocks.importPreviewUrl,
  },
}));
vi.mock('@/features/import-batches', () => ({ openImportBatchWizard: mocks.openWizard }));
vi.mock('@/features/mod-runtime', () => ({
  useUpdateModThumbnail: () => ({ mutateAsync: mocks.updateThumbnail }),
  useImportModPreviewFromUrl: () => ({ mutateAsync: mocks.importPreviewUrl }),
}));
vi.mock('@/shared/lib/hooks/useFileDrop', () => ({
  useFileDrop: ({ onDrop }: { onDrop: (paths: string[], position: DragPosition) => void }) => {
    mocks.drop = onDrop;
    return { isDragging: false, dragPosition: null };
  },
}));
vi.mock('@/shared/lib/hooks/useDragAutoScroll', () => ({ useDragAutoScroll: vi.fn() }));

describe('folder grid import routing', () => {
  const paths = ['D:/Incoming/Mod'];
  const selectedPath = 'D:/Mods/Characters/A';

  function options(
    explorerSubPath = selectedPath,
    selectedObjectFolderPath: string | null = selectedPath,
  ) {
    const grid = document.createElement('div');
    grid.getBoundingClientRect = () => ({
      x: 300,
      y: 0,
      left: 300,
      top: 0,
      right: 900,
      bottom: 600,
      width: 600,
      height: 600,
      toJSON: () => ({}),
    });
    return {
      parentRef: { current: grid },
      dropTargetRef: { current: grid },
      activeGameId: 'game-a',
      activeModPath: 'D:/Mods',
      selectedObjectFolderPath,
      explorerSubPath,
    };
  }

  beforeEach(() => {
    vi.clearAllMocks();
    mocks.objects.mockResolvedValue({ objects: [{ id: 'object-a', folder_path: 'Characters/A' }] });
    mocks.updateThumbnail.mockResolvedValue('D:/Mods/Characters/A/Mod1/preview.png');
    mocks.drop = null;
  });

  it('detects single cover image paths accurately', () => {
    expect(isSingleCoverImagePath(['D:/cover.png'])).toBe(true);
    expect(isSingleCoverImagePath(['D:/cover.WEBP'])).toBe(true);
    expect(isSingleCoverImagePath(['D:/a.png', 'D:/b.png'])).toBe(false);
    expect(isSingleCoverImagePath(['D:/mod.zip'])).toBe(false);
  });

  it('routes a single dropped image directly to card thumbnail update when hitting a card', async () => {
    const input = options();
    const card = document.createElement('div');
    card.dataset.folderDropPath = 'Characters/A/Mod1';
    input.dropTargetRef.current?.appendChild(card);
    const originalElementFromPoint = document.elementFromPoint;
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => card,
    });
    try {
      renderHook(() => useFolderGridImport(input));
      await act(async () => mocks.drop?.(['D:/new-cover.jpg'], { x: 500, y: 120 }));
      expect(mocks.updateThumbnail).toHaveBeenCalledExactlyOnceWith({
        gameId: 'game-a',
        folderPath: 'Characters/A/Mod1',
        sourcePath: 'D:/new-cover.jpg',
      });
      expect(mocks.openWizard).not.toHaveBeenCalled();
    } finally {
      Object.defineProperty(document, 'elementFromPoint', {
        configurable: true,
        value: originalElementFromPoint,
      });
    }
  });

  it('ignores native drops on the sidebar without querying or launching a second wizard', async () => {
    renderHook(() => useFolderGridImport(options()));
    await act(async () => mocks.drop?.(paths, { x: 30, y: 100 }));
    expect(mocks.objects).not.toHaveBeenCalled();
    expect(mocks.openWizard).not.toHaveBeenCalled();
  });

  it('launches one specific import for a drop inside the grid', async () => {
    renderHook(() => useFolderGridImport(options()));
    await act(async () => mocks.drop?.(paths, { x: 500, y: 100 }));
    expect(mocks.openWizard).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        targetObjectId: 'object-a',
        targetSubpath: null,
        paths,
      }),
    );
  });

  it('accepts drops on an empty grid whose scroll container is hidden', async () => {
    const input = options();
    input.parentRef = { current: document.createElement('div') };
    renderHook(() => useFolderGridImport(input));
    await act(async () => mocks.drop?.(paths, { x: 500, y: 100 }));
    expect(mocks.openWizard).toHaveBeenCalledOnce();
  });

  it.each([
    [selectedPath, null],
    [`${selectedPath}/Variants/Blue`, 'Variants/Blue'],
    ['d:\\mods\\characters\\a\\Variants\\Blue', 'Variants/Blue'],
  ])('sends an object-relative subpath for %s', async (explorerSubPath, targetSubpath) => {
    const { result } = renderHook(() => useFolderGridImport(options(explorerSubPath ?? undefined)));
    await act(async () => result.current.handleImportFiles(paths));
    expect(mocks.openWizard).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        flow: 'specific_import',
        targetObjectId: 'object-a',
        targetSubpath,
      }),
    );
  });

  it('does not append the current explorer path to an auto-selected destination', async () => {
    const { result } = renderHook(() => useFolderGridImport(options('D:/Mods/Unregistered', null)));
    await act(async () => result.current.handleImportFiles(paths));
    expect(mocks.objects).not.toHaveBeenCalled();
    expect(mocks.openWizard).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        flow: 'auto_import',
        targetObjectId: null,
        targetSubpath: null,
      }),
    );
  });

  it('resolves the registered object when workspace navigation uses game-relative paths', async () => {
    const input = options('Characters/A/Variants', 'Characters/A');
    const { result } = renderHook(() => useFolderGridImport(input));
    await act(async () => result.current.handleImportFiles(paths));
    expect(mocks.openWizard).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        flow: 'specific_import',
        targetObjectId: 'object-a',
        targetSubpath: 'Variants',
      }),
    );
  });

  it('cancels stale cover import mutation when activeGameId switches mid-operation', async () => {
    let resolveMutation: ((value: string) => void) | undefined;
    mocks.importPreviewUrl.mockImplementationOnce(
      () =>
        new Promise<string>((resolve) => {
          resolveMutation = resolve;
        }),
    );

    const initialInput = options();
    const { result, rerender } = renderHook(
      (props: ReturnType<typeof options>) => useFolderGridImport(props),
      { initialProps: initialInput },
    );

    let pendingDrop: Promise<void> | undefined;
    act(() => {
      pendingDrop = result.current.handleDropCoverImageUrl(
        'Characters/A/Mod1',
        'Mod1',
        'https://images.gamebanana.com/cover.png',
      );
    });

    rerender({ ...initialInput, activeGameId: 'game-b' });
    await act(async () => {
      resolveMutation?.('D:/Mods/Characters/A/Mod1/preview.png');
      await pendingDrop;
    });

    expect(mocks.importPreviewUrl).toHaveBeenCalledOnce();
    expect(mocks.updateThumbnail).not.toHaveBeenCalled();
  });
});
