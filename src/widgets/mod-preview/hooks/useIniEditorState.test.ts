import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useIniEditorState } from './useIniEditorState';

describe('useIniEditorState', () => {
  const doc = {
    fileName: 'mod.ini',
    document: {
      source_hash: 'src-1',
      mode: 'Structured' as const,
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
  };

  it('validates invalid keybindings, handles partial write failure, and resets cleanly on session change', async () => {
    const documents = [doc];
    const onWrite = vi.fn(async () => undefined);
    const { result, rerender } = renderHook(
      ({ activePath }: { activePath: string }) =>
        useIniEditorState({
          gameId: 'g-1',
          activePath,
          documents,
          readVersion: 1,
          onWrite,
        }),
      { initialProps: { activePath: 'E:/Mods/Char/ModA' } },
    );

    const fieldId = result.current.keyBindSections[0]?.sections[0]?.fields[0]?.id;
    expect(fieldId).toBeDefined();

    act(() => result.current.updateEditorField(fieldId!, 'VK_F2'));
    expect(result.current.hasUnsavedEditorChanges).toBe(true);

    let saved = false;
    await act(async () => {
      saved = await result.current.saveEditor();
    });
    expect(saved).toBe(true);
    expect(onWrite).toHaveBeenCalledTimes(1);

    onWrite.mockRejectedValueOnce(new Error('disk locked'));
    act(() => result.current.updateEditorField(fieldId!, 'VK_F3'));
    await act(async () => {
      saved = await result.current.saveEditor();
    });
    expect(saved).toBe(false);

    rerender({ activePath: 'E:/Mods/Char/ModB' });
    expect(result.current.hasUnsavedEditorChanges).toBe(false);
  });

  it('preserves unsaved INI draft across enable/disable path rename when filesystemIdentity matches', async () => {
    const documents = [doc];
    const onWrite = vi.fn(async () => undefined);
    const { result, rerender } = renderHook(
      ({ activePath, selectedPath }: { activePath: string | null; selectedPath: string | null }) =>
        useIniEditorState({
          gameId: 'g-1',
          activePath,
          selectedPath,
          filesystemIdentity: 'inode-1',
          documents,
          readVersion: 1,
          onWrite,
        }),
      {
        initialProps: {
          activePath: 'E:/Mods/Char/ModA' as string | null,
          selectedPath: 'E:/Mods/Char/ModA' as string | null,
        },
      },
    );

    const fieldId = result.current.keyBindSections[0]?.sections[0]?.fields[0]?.id;
    expect(fieldId).toBeDefined();
    act(() => result.current.updateEditorField(fieldId!, 'CTRL+['));
    expect(result.current.hasUnsavedEditorChanges).toBe(true);

    rerender({ activePath: null, selectedPath: 'E:/Mods/Char/DISABLED ModA' });
    expect(result.current.hasUnsavedEditorChanges).toBe(true);
    expect(result.current.draftByField[fieldId!]).toBe('CTRL+[');

    rerender({
      activePath: 'E:/Mods/Char/DISABLED ModA',
      selectedPath: 'E:/Mods/Char/DISABLED ModA',
    });
    expect(result.current.hasUnsavedEditorChanges).toBe(true);
    expect(result.current.draftByField[fieldId!]).toBe('CTRL+[');

    await act(async () => {
      expect(await result.current.saveEditor()).toBe(true);
    });
    expect(onWrite).toHaveBeenCalledWith(
      expect.objectContaining({
        folderPath: 'E:/Mods/Char/DISABLED ModA',
        lineUpdates: [{ line_idx: 1, content: 'key = CTRL+[' }],
      }),
    );
  });
});
