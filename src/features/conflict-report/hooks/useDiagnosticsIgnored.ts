import { useCallback, useEffect, useState } from 'react';
import {
  DIAGNOSTICS_IGNORED_EVENT,
  type IgnorableItemScope,
  readIgnoredItems,
  toggleIgnoredItem,
} from '@/shared/lib/diagnosticsIgnore';

export function useDiagnosticsIgnored(gameId: string | null) {
  const [ignoredItems, setIgnoredItems] = useState<Set<string>>(() => readIgnoredItems(gameId));

  useEffect(() => {
    setIgnoredItems(readIgnoredItems(gameId));
  }, [gameId]);

  useEffect(() => {
    if (!gameId || typeof window === 'undefined') return;
    const onChanged = (event: Event) => {
      const detail = (event as CustomEvent<{ gameId?: string }>).detail;
      if (!detail?.gameId || detail.gameId === gameId) {
        setIgnoredItems(readIgnoredItems(gameId));
      }
    };
    window.addEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
    return () => window.removeEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
  }, [gameId]);

  const toggleIgnored = useCallback(
    (scope: IgnorableItemScope, itemId: string) => {
      if (!gameId) return;
      toggleIgnoredItem(gameId, scope, itemId);
      setIgnoredItems(readIgnoredItems(gameId));
    },
    [gameId],
  );

  return { ignoredItems, toggleIgnored };
}
