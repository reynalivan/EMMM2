import { getCurrentWindow } from '@tauri-apps/api/window';

export function bindSplashWindowControls(): void {
  const controls = document.getElementById('splash-window-controls');
  if (!controls) return;

  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    controls.style.display = 'none';
    return;
  }

  const appWindow = getCurrentWindow();
  const minBtn = document.getElementById('splash-win-min');
  const maxBtn = document.getElementById('splash-win-max');
  const closeBtn = document.getElementById('splash-win-close');

  minBtn?.addEventListener('click', () => {
    void appWindow.minimize().catch(() => undefined);
  });
  maxBtn?.addEventListener('click', () => {
    void appWindow.toggleMaximize().catch(() => undefined);
  });
  closeBtn?.addEventListener('click', () => {
    void appWindow.close().catch(() => undefined);
  });
}
