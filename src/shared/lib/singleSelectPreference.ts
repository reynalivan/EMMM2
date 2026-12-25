const SINGLE_SELECT_CHANGE_EVENT = 'emmm:single-select-changed';

export interface SingleSelectChangeDetail {
  gameId: string;
  objectId: string;
  enabled: boolean;
}

function storageKey(gameId: string, objectId: string): string {
  return `emmm:single-select:${gameId}:${objectId}`;
}

export function getObjectSingleSelect(gameId: string | null, objectId: string | null): boolean {
  if (!gameId || !objectId || typeof window === 'undefined') return false;
  try {
    return window.localStorage.getItem(storageKey(gameId, objectId)) === '1';
  } catch {
    return false;
  }
}

export function setObjectSingleSelect(gameId: string, objectId: string, enabled: boolean): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(storageKey(gameId, objectId), enabled ? '1' : '0');
  } catch {
    // Ignore storage quota errors for optional preference.
  }
  window.dispatchEvent(
    new CustomEvent<SingleSelectChangeDetail>(SINGLE_SELECT_CHANGE_EVENT, {
      detail: { gameId, objectId, enabled },
    }),
  );
}

export function subscribeObjectSingleSelect(
  gameId: string | null,
  objectId: string | null,
  onChange: (enabled: boolean) => void,
): () => void {
  if (!gameId || !objectId || typeof window === 'undefined') return () => undefined;
  const handler = (event: Event) => {
    const detail = (event as CustomEvent<SingleSelectChangeDetail>).detail;
    if (detail && detail.gameId === gameId && detail.objectId === objectId) {
      onChange(detail.enabled);
    }
  };
  window.addEventListener(SINGLE_SELECT_CHANGE_EVENT, handler);
  return () => window.removeEventListener(SINGLE_SELECT_CHANGE_EVENT, handler);
}
