import { useEffect } from 'react';

interface UsePreviewEffectsOptions {
  activePath: string | null;
  canEdit?: boolean;
  isBusy?: boolean;
  pasteThumbnailFromClipboard: () => Promise<void>;
}

export function usePreviewEffects({
  activePath,
  canEdit = true,
  isBusy = false,
  pasteThumbnailFromClipboard,
}: UsePreviewEffectsOptions): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const isPaste = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'v';
      if (!isPaste || !activePath || !canEdit || isBusy) {
        return;
      }

      const target = event.target as EventTarget | null;
      const elementTarget = target instanceof Element ? target : null;
      if (elementTarget?.closest('dialog[open]') || document.querySelector('dialog[open]')) {
        return;
      }

      const htmlTarget = target instanceof HTMLElement ? target : null;
      const editable =
        htmlTarget?.tagName === 'INPUT' ||
        htmlTarget?.tagName === 'TEXTAREA' ||
        htmlTarget?.tagName === 'SELECT' ||
        htmlTarget?.isContentEditable === true;
      if (editable) {
        return;
      }

      event.preventDefault();
      void pasteThumbnailFromClipboard();
    };

    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [activePath, canEdit, isBusy, pasteThumbnailFromClipboard]);
}
