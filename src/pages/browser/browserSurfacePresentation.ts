const MIN_LIVE_BROWSER_WIDTH_PX = 560;
const DOWNLOAD_PANEL_WIDTH_PX = 400;
const LIBRARY_PANEL_WIDTH_PX = 512;

export type BrowserSidePanel = 'downloads' | 'library' | null;
export type BrowserSidePanelLayout = 'none' | 'docked' | 'full';

export interface BrowserSurfacePresentation {
  visibility: 'visible' | 'hidden';
  focus: 'browser' | 'dom';
  /**
   * When true and `visibility === 'hidden'`, capture a freeze-frame snapshot of
   * the active WebView2 tab before hiding the native child HWND so overlays,
   * dialogs, and floating menus render cleanly over the visible webpage instead
   * of a blank void.
   */
  freezeSurface: boolean;
}

interface BrowserSurfacePresentationInput {
  activeSidePanel: BrowserSidePanel;
  availableWidth: number;
  hasBlockingOverlay: boolean;
  hasGlobalOverlay?: boolean;
  hasNavigationError?: boolean;
  isAppMenuOpen: boolean;
  isFindBarOpen?: boolean;
  isFloatingChromeOpen?: boolean;
}

function getSidePanelWidth(panel: Exclude<BrowserSidePanel, null>): number {
  return panel === 'downloads' ? DOWNLOAD_PANEL_WIDTH_PX : LIBRARY_PANEL_WIDTH_PX;
}

export function getBrowserSidePanelLayout(
  activeSidePanel: BrowserSidePanel,
  availableWidth: number,
): BrowserSidePanelLayout {
  if (!activeSidePanel) return 'none';

  return availableWidth >= MIN_LIVE_BROWSER_WIDTH_PX + getSidePanelWidth(activeSidePanel)
    ? 'docked'
    : 'full';
}

export function getBrowserSurfacePresentation({
  activeSidePanel,
  availableWidth,
  hasBlockingOverlay,
  hasGlobalOverlay = false,
  hasNavigationError = false,
  isAppMenuOpen,
  isFindBarOpen = false,
  isFloatingChromeOpen = false,
}: BrowserSurfacePresentationInput): BrowserSurfacePresentation {
  const isFullSidePanel = getBrowserSidePanelLayout(activeSidePanel, availableWidth) === 'full';

  if (isFullSidePanel || hasNavigationError) {
    return { visibility: 'hidden', focus: 'dom', freezeSurface: false };
  }

  if (hasBlockingOverlay || hasGlobalOverlay || isAppMenuOpen || isFloatingChromeOpen) {
    return { visibility: 'hidden', focus: 'dom', freezeSurface: true };
  }

  const hasDomControl = Boolean(activeSidePanel) || isFindBarOpen;

  return {
    visibility: 'visible',
    focus: hasDomControl ? 'dom' : 'browser',
    freezeSurface: false,
  };
}
