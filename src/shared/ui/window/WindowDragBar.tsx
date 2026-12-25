import { WindowControls } from './WindowControls';

export function WindowDragBar() {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    return null;
  }

  return (
    <div
      className="pointer-events-none fixed inset-x-0 top-0 z-50 flex h-10 select-none items-center justify-end px-2"
      data-testid="window-drag-bar"
    >
      <div
        data-tauri-drag-region
        aria-hidden="true"
        className="pointer-events-auto absolute inset-0"
      />
      <div className="pointer-events-auto relative z-10 flex items-center">
        <WindowControls hideDivider />
      </div>
    </div>
  );
}
