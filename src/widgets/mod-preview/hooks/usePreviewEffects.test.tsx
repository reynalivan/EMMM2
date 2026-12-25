import { fireEvent, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { usePreviewEffects } from './usePreviewEffects';

describe('usePreviewEffects', () => {
  afterEach(() => {
    document.body.innerHTML = '';
  });

  it('ignores Ctrl+V when read-only, busy, select-focused, or a modal dialog is open', () => {
    const pasteThumbnailFromClipboard = vi.fn().mockResolvedValue(undefined);
    const { rerender } = renderHook(
      ({ activePath, canEdit, isBusy }) =>
        usePreviewEffects({ activePath, canEdit, isBusy, pasteThumbnailFromClipboard }),
      {
        initialProps: {
          activePath: 'E:/Mods/ModA' as string | null,
          canEdit: false,
          isBusy: false,
        },
      },
    );

    fireEvent.keyDown(window, { key: 'v', ctrlKey: true });
    expect(pasteThumbnailFromClipboard).not.toHaveBeenCalled();

    rerender({ activePath: 'E:/Mods/ModA', canEdit: true, isBusy: true });
    fireEvent.keyDown(window, { key: 'v', ctrlKey: true });
    expect(pasteThumbnailFromClipboard).not.toHaveBeenCalled();

    rerender({ activePath: 'E:/Mods/ModA', canEdit: true, isBusy: false });
    const select = document.createElement('select');
    document.body.appendChild(select);
    fireEvent.keyDown(select, { key: 'v', ctrlKey: true });
    expect(pasteThumbnailFromClipboard).not.toHaveBeenCalled();

    const dialog = document.createElement('dialog');
    dialog.setAttribute('open', '');
    document.body.appendChild(dialog);
    fireEvent.keyDown(window, { key: 'v', ctrlKey: true });
    expect(pasteThumbnailFromClipboard).not.toHaveBeenCalled();

    dialog.remove();
    fireEvent.keyDown(window, { key: 'v', ctrlKey: true });
    expect(pasteThumbnailFromClipboard).toHaveBeenCalledTimes(1);
  });
});
