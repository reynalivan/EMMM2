import { describe, expect, it } from 'vitest';
import {
  getBrowserSidePanelLayout,
  getBrowserSurfacePresentation,
} from './browserSurfacePresentation';

describe('browser surface presentation', () => {
  it('keeps the browser visible and focused when no browser UI is open', () => {
    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'visible', focus: 'browser', freezeSurface: false });
  });

  it('keeps the browser visible with DOM focus for docked side panel or live find bar', () => {
    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: 'downloads',
        availableWidth: 1200,
        hasBlockingOverlay: false,
        isAppMenuOpen: false,
        isFindBarOpen: true,
      }),
    ).toEqual({
      visibility: 'visible',
      focus: 'dom',
      freezeSurface: false,
    });
  });

  it('freezes the browser into a snapshot when floating menus, app menu, or overlays open', () => {
    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: 'downloads',
        availableWidth: 1200,
        hasBlockingOverlay: true,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: true });

    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        isAppMenuOpen: true,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: true });

    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        isAppMenuOpen: false,
        isFloatingChromeOpen: true,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: true });

    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        hasGlobalOverlay: true,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: true });
  });

  it('freezes native browser content when a global overlay is active', () => {
    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        hasGlobalOverlay: true,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: true });
  });

  it('uses a full panel when the remaining browser viewport would be too narrow', () => {
    expect(getBrowserSidePanelLayout('downloads', 959)).toBe('full');
    expect(getBrowserSidePanelLayout('downloads', 960)).toBe('docked');
    expect(getBrowserSidePanelLayout('library', 1071)).toBe('full');
    expect(getBrowserSidePanelLayout('library', 1072)).toBe('docked');
  });

  it('hides without snapshot while a side panel or navigation error occupies the full viewport', () => {
    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: 'library',
        availableWidth: 700,
        hasBlockingOverlay: false,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: false });

    expect(
      getBrowserSurfacePresentation({
        activeSidePanel: null,
        availableWidth: 1200,
        hasBlockingOverlay: false,
        hasNavigationError: true,
        isAppMenuOpen: false,
      }),
    ).toEqual({ visibility: 'hidden', focus: 'dom', freezeSurface: false });
  });
});
