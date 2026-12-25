import { useEffect } from 'react';

function isKeyCaptureActive(): boolean {
  if (typeof document === 'undefined') return false;
  if (document.querySelector('[data-keycapture-active="true"]')) return true;
  const active = document.activeElement;
  if (active instanceof HTMLElement && active.dataset.keycapture === 'true') return true;
  return false;
}

export function useQuickSwitcherShortcut(onToggle: () => void): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        if (isKeyCaptureActive()) return;
        event.preventDefault();
        onToggle();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onToggle]);
}
