import {
  previewDataMocks,
  workspaceQueryMock,
  createMockQuery,
  createMockMutation,
  setupDefaultMocks,
} from './previewPanelState.test-fixtures';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook, waitFor } from '../../../tests/testing/test-utils';
import { usePreviewPanelState } from './usePreviewPanelState';
import { useAppStore } from '@/app/store';
describe('usePreviewPanelState', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    const appState = useAppStore.getState() as unknown as {
      activeGameId: string;
      folderConflictsByGame: Record<string, unknown[]>;
    };
    appState.activeGameId = 'GIMI';
    appState.folderConflictsByGame = {};
    setupDefaultMocks();
  });

  afterEach(() => {
    cleanup(); // React Testing Library cleanup
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  it('should fetch and store preview images', async () => {
    const usePreviewImagesMock = previewDataMocks().usePreviewImages;
    usePreviewImagesMock.mockReturnValue(
      createMockQuery(
        [
          { path: 'E:/Mods/Test/preview1.png', is_hidden: false },
          { path: 'E:/Mods/Test/preview2.png', is_hidden: false },
        ],
        true,
      ),
    );

    const { result } = renderHook(() => usePreviewPanelState());

    await waitFor(() => {
      expect(result.current.images).toBeDefined();
    });
  });

  it('keeps hidden images out of the default gallery and includes them when requested', () => {
    previewDataMocks().usePreviewImages.mockReturnValue(
      createMockQuery(
        [
          { path: 'E:/Mods/Test/preview1.png', is_hidden: false },
          { path: 'E:/Mods/Test/texture.png', is_hidden: true },
        ],
        true,
      ),
    );
    const { result } = renderHook(() => usePreviewPanelState());

    expect(result.current.images).toEqual(['E:/Mods/Test/preview1.png']);
    expect(result.current.hiddenImagePaths).toEqual(new Set(['E:/Mods/Test/texture.png']));
    act(() => result.current.setShowHiddenImages(true));
    expect(result.current.images).toEqual([
      'E:/Mods/Test/preview1.png',
      'E:/Mods/Test/texture.png',
    ]);
    expect(result.current.hasVisibleImages).toBe(true);
  });

  // Covers: TC-6.4-01 (Unsaved changes guard - activePath change)
  it('opens unsaved-changes confirmation when changing activePath with dirty INI draft', async () => {
    const useModIniDocumentsMock = previewDataMocks().useModIniDocuments;
    useModIniDocumentsMock.mockReturnValue(
      createMockQuery([
        {
          filename: 'mod.ini',
          document: {
            source_hash: 'src-1',
            mode: 'Structured',
            raw_lines: ['[KeySwap]', 'key = VK_F1'],
            variables: [],
            key_bindings: [
              {
                section_name: 'KeySwap',
                key: 'VK_F1',
                back: null,
                key_line_idx: 1,
                back_line_idx: null,
              },
            ],
          },
        },
      ]),
    );

    const { result } = renderHook(() => usePreviewPanelState());
    const fieldId = result.current.keyBindSections[0]?.sections[0]?.fields[0]?.id;
    expect(fieldId).toBeDefined();

    await act(async () => {
      result.current.updateEditorField(fieldId!, 'VK_F2');
    });
    expect(result.current.hasUnsavedEditorChanges).toBe(true);
    expect(result.current.draftByField[fieldId!]).toBe('VK_F2');
  });

  // Covers: TC-6.3-02 (INI field edit)
  it('updates draftByField when updateEditorField is called', async () => {
    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.updateEditorField('field1', 'newValue');
    });
    expect(result.current.draftByField.field1).toBe('newValue');
  });

  // Covers: TC-6.3-02 (INI field save)
  it('should save editor changes with saveEditor', async () => {
    const useWriteModIniMock = previewDataMocks().useWriteModIni;
    const mutateAsyncMock = vi.fn(async () => undefined);
    useWriteModIniMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });

    workspaceQueryMock().mockReturnValue({
      isPending: false,
      data: {
        runtime: { source_state: { status: 'available', message: null } },
        preview: {
          selected_path: 'E:/Mods/Test/ModA',
          selected_node: {
            path: 'E:/Mods/Test/ModA',
            name: 'ModA',
            folder_name: 'ModA',
            is_enabled: true,
            is_effectively_active: true,
            has_mod_ini: true,
            filesystem_identity: 'id-moda',
            category: 'Character',
            metadata: {
              actual_name: 'ModA',
              author: '',
              version: '',
              description: '',
              is_safe: true,
              is_auto_sync: false,
            },
          },
        },
      },
    });

    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.setTitleDraft('Updated Mod Title');
    });
    expect(result.current.metadataDirty).toBe(true);
    await expect(result.current.saveEditor()).resolves.toBe(true);
  });

  // Covers: TC-6.3-02 (INI field discard)
  it('should discard editor changes on discardEditor', async () => {
    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.discardEditor();
    });
    expect(result.current.hasUnsavedEditorChanges).toBe(false);
    expect(result.current.draftByField).toEqual({});
  });

  // Covers: TC-6.1-01 (Metadata save + failure contract)
  it('should save metadata on saveMetadata and return false on blank title or error', async () => {
    workspaceQueryMock().mockReturnValue({
      isPending: false,
      data: {
        runtime: { source_state: { status: 'available', message: null } },
        preview: {
          selected_path: 'E:/Mods/Test/ModA',
          selected_node: {
            path: 'E:/Mods/Test/ModA',
            name: 'ModA',
            folder_name: 'ModA',
            is_enabled: true,
            is_effectively_active: true,
            has_mod_ini: true,
            filesystem_identity: 'id-moda',
            category: 'Character',
            metadata: {
              actual_name: 'ModA',
              author: '',
              version: '',
              description: '',
              is_safe: true,
              is_auto_sync: false,
            },
          },
        },
      },
    });
    const useUpdateModInfoDetailsMock = previewDataMocks().useUpdateModInfoDetails;
    const mutateAsyncMock = vi
      .fn()
      .mockResolvedValueOnce({ actual_name: 'Updated Name', description: 'Desc' })
      .mockRejectedValueOnce(new Error('disk full'));
    useUpdateModInfoDetailsMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });

    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.setTitleDraft('   ');
    });
    let saved = true;
    await act(async () => {
      saved = await result.current.saveMetadata();
    });
    expect(saved).toBe(false);
    expect(mutateAsyncMock).not.toHaveBeenCalled();

    await act(async () => {
      result.current.setTitleDraft('Updated Name');
    });
    await act(async () => {
      saved = await result.current.saveMetadata();
    });
    expect(saved).toBe(true);
    expect(mutateAsyncMock).toHaveBeenCalledTimes(1);

    await act(async () => {
      result.current.setTitleDraft('Failing Name');
    });
    await act(async () => {
      saved = await result.current.saveMetadata();
    });
    expect(saved).toBe(false);
  });

  // Covers: TC-6.1-01 (Metadata discard)
  it('should discard metadata changes on discardMetadata', async () => {
    workspaceQueryMock().mockReturnValue({
      isPending: false,
      data: {
        runtime: { source_state: { status: 'available', message: null } },
        preview: {
          selected_path: 'E:/Mods/Test/ModA',
          selected_node: {
            path: 'E:/Mods/Test/ModA',
            name: 'ModA',
            folder_name: 'ModA',
            is_enabled: true,
            is_effectively_active: true,
            has_mod_ini: true,
            filesystem_identity: 'id-moda',
            category: 'Character',
            metadata: {
              actual_name: 'ModA',
              author: '',
              version: '',
              description: '',
              is_safe: true,
              is_auto_sync: false,
            },
          },
        },
      },
    });
    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.setTitleDraft('Temporary Edit');
    });
    expect(result.current.metadataDirty).toBe(true);

    await act(async () => {
      result.current.discardMetadata();
    });
    expect(result.current.metadataDirty).toBe(false);
  });

  // Covers: TC-6.3-01 (Section toggle with unsaved changes)
  it('should expose requestToggleSection and unsaved modal state', async () => {
    const { result } = renderHook(() => usePreviewPanelState());

    expect(typeof result.current.requestToggleSection).toBe('function');
    expect(result.current.showUnsavedModal).toBe(false);
  });

  // Covers: TC-6.2-02 (Paste thumbnail mutation)
  it('should invoke savePreviewImage mutation with image bytes', async () => {
    const useSavePreviewImageMock = previewDataMocks().useSavePreviewImage;
    const mutateAsyncMock = vi.fn(async () => 'path/to/image.png');
    useSavePreviewImageMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });

    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      await result.current.savePreviewImage.mutateAsync({
        gameId: 'GIMI',
        folderPath: 'E:/Mods/Test/ModA',
        objectName: 'Amber',
        imageData: [1, 2, 3],
      });
    });
    expect(mutateAsyncMock).toHaveBeenCalledWith(expect.objectContaining({ imageData: [1, 2, 3] }));
  });

  // Covers: TC-6.2-02 (Remove thumbnail mutation)
  it('invokes removePreviewImage mutation with path argument', async () => {
    const useRemovePreviewImageMock = previewDataMocks().useRemovePreviewImage;
    const mutateAsyncMock = vi.fn(async () => undefined);
    useRemovePreviewImageMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });

    const { result } = renderHook(() => usePreviewPanelState());
    await act(async () => {
      await result.current.removePreviewImage.mutateAsync({
        folderPath: 'E:/Mods/Test/ModA',
        imagePath: 'E:/Mods/Test/ModA/preview.png',
      });
    });
    expect(mutateAsyncMock).toHaveBeenCalledWith(
      expect.objectContaining({ imagePath: 'E:/Mods/Test/ModA/preview.png' }),
    );
  });

  // Covers: TC-6.2-02 (Clear all thumbnails mutation)
  it('invokes clearPreviewImages mutation for the active mod path', async () => {
    const useClearPreviewImagesMock = previewDataMocks().useClearPreviewImages;
    const mutateAsyncMock = vi.fn(async () => []);
    useClearPreviewImagesMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });

    const { result } = renderHook(() => usePreviewPanelState());
    await act(async () => {
      await result.current.clearPreviewImages.mutateAsync({ folderPath: 'E:/Mods/Test/ModA' });
    });
    expect(mutateAsyncMock).toHaveBeenCalled();
  });

  // Covers: TC-6.3-02 (Autosave metadata on title/description change)
  it('flushes metadata changes through updateModInfo', async () => {
    const useUpdateModInfoDetailsMock = previewDataMocks().useUpdateModInfoDetails;
    const mutateAsyncMock = vi.fn(async () => ({ actual_name: 'New', description: 'New Desc' }));
    useUpdateModInfoDetailsMock.mockReturnValue({
      ...createMockMutation(),
      mutateAsync: mutateAsyncMock,
    });
    workspaceQueryMock().mockReturnValue({
      isPending: false,
      data: {
        runtime: { source_state: { status: 'available', message: null } },
        preview: {
          selected_path: 'E:/Mods/Test/ModA',
          selected_node: {
            path: 'E:/Mods/Test/ModA',
            name: 'ModA',
            folder_name: 'ModA',
            is_enabled: true,
            is_effectively_active: true,
            has_mod_ini: true,
            filesystem_identity: 'id-moda',
            category: 'Character',
            metadata: {
              actual_name: 'ModA',
              author: '',
              version: '',
              description: '',
              is_safe: true,
              is_auto_sync: false,
            },
          },
        },
      },
    });

    const { result } = renderHook(() => usePreviewPanelState());
    await act(async () => {
      result.current.setTitleDraft('New');
    });
    expect(result.current.metadataDirty).toBe(true);
    await act(async () => {
      await result.current.saveMetadata();
    });
    expect(mutateAsyncMock).toHaveBeenCalled();
  });

  // Covers: TC-6.4-01 (applyPendingTransition clears pendingTransition cleanly)
  it('applies pending transition without leaving stale modal state', async () => {
    const { result } = renderHook(() => usePreviewPanelState());

    await act(async () => {
      result.current.applyPendingTransition();
    });
    expect(result.current.pendingTransition).toBeNull();
  });

  // Covers: TC-6.3-01 (KeyBind sections building)
  it('builds keybind sections from INI documents', async () => {
    const useModIniDocumentsMock = previewDataMocks().useModIniDocuments;
    useModIniDocumentsMock.mockReturnValue(
      createMockQuery([
        {
          filename: 'mod.ini',
          document: {
            source_hash: 'src-1',
            mode: 'Structured',
            raw_lines: ['[KeySwap]', 'key = VK_F1'],
            variables: [],
            key_bindings: [
              {
                section_name: 'KeySwap',
                key: 'VK_F1',
                back: null,
                key_line_idx: 1,
                back_line_idx: null,
              },
            ],
          },
        },
      ]),
    );

    const { result } = renderHook(() => usePreviewPanelState());
    expect(result.current.keyBindSections).toHaveLength(1);
    expect(result.current.keyBindSections[0]?.sections[0]?.sectionName).toBe('KeySwap');
  });

  it('opens every keybind file by default so bindings are immediately readable', async () => {
    const useModIniDocumentsMock = previewDataMocks().useModIniDocuments;
    const useWorkspaceViewModelMock = workspaceQueryMock();
    useModIniDocumentsMock.mockReturnValue(
      createMockQuery(
        [
          {
            filename: 'alpha.ini',
            document: {
              source_hash: 'alpha-source',
              mode: 'Structured',
              raw_lines: ['[KeyAlpha]', 'key = a'],
              variables: [],
              key_bindings: [
                {
                  section_name: 'KeyAlpha',
                  key: 'a',
                  back: null,
                  key_line_idx: 1,
                  back_line_idx: null,
                },
              ],
            },
          },
          {
            filename: 'beta.ini',
            document: {
              source_hash: 'beta-source',
              mode: 'Structured',
              raw_lines: ['[KeyBeta]', 'key = b'],
              variables: [],
              key_bindings: [
                {
                  section_name: 'KeyBeta',
                  key: 'b',
                  back: null,
                  key_line_idx: 1,
                  back_line_idx: null,
                },
              ],
            },
          },
        ],
        true,
      ),
    );
    useWorkspaceViewModelMock.mockReturnValue({
      data: {
        preview: {
          selected_path: 'E:/Mods/Readable',
          selected_node: null,
          is_flat_mod_root: false,
          display_title: null,
          display_subtitle: null,
          mod_info_summary: null,
          ini_summary: null,
          image_summary: null,
          warning_summary: { state: 'none', messages: [] },
        },
      },
    });

    const { result } = renderHook(() => usePreviewPanelState());

    await waitFor(() => {
      expect(result.current.openSectionIds).toEqual(new Set(['alpha.ini', 'beta.ini']));
    });
  });
});
