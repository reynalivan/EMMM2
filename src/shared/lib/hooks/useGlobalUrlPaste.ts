import { useEffect } from 'react';
import { useAppStore } from '@/app/store';
import i18n from '@/shared/i18n/config';
import { isEditableKeyboardTarget } from '@/shared/lib/isEditableTarget';
import { parseGameBananaModUrl } from '@/shared/lib/gamebananaUrl';
import { toast } from '@/shared/ui/toast';

const URL_LIKE_RE = /^https:\/\//i;

/**
 * Listens for non-input global paste events (`Ctrl+V` outside editable fields and
 * outside the embedded Web Browser) containing a valid HTTPS GameBanana mod URL and
 * jumps directly to Discover's Mod Detail modal.
 */
export function useGlobalUrlPaste(enabled: boolean): void {
  useEffect(() => {
    if (!enabled) return;

    const handlePaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || isEditableKeyboardTarget(event.target)) {
        return;
      }
      if (typeof document !== 'undefined' && document.querySelector('dialog[open]')) {
        return;
      }
      const { workspaceView, activeGameId, openDiscoverModTarget } = useAppStore.getState();
      if (workspaceView === 'browser') {
        return;
      }
      const raw = event.clipboardData?.getData('text/plain')?.trim() ?? '';
      if (!raw || !URL_LIKE_RE.test(raw)) {
        return;
      }
      const modId = parseGameBananaModUrl(raw);
      if (!modId) {
        return;
      }
      if (!activeGameId) {
        toast.warning(i18n.t('layout:game_selector.no_active_game'));
        return;
      }
      event.preventDefault();
      openDiscoverModTarget(modId, null, null);
    };

    window.addEventListener('paste', handlePaste);
    return () => window.removeEventListener('paste', handlePaste);
  }, [enabled]);
}
