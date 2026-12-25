import { renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useFolderGridNav } from './useFolderGridNav';

const { mockNavigateWorkspaceExplorer, mockFocusWorkspaceObject } = vi.hoisted(() => ({
  mockNavigateWorkspaceExplorer: vi.fn(),
  mockFocusWorkspaceObject: vi.fn(),
}));

vi.mock('@/features/workspace-runtime', () => ({
  navigateWorkspaceExplorer: mockNavigateWorkspaceExplorer,
  focusWorkspaceObject: mockFocusWorkspaceObject,
}));

describe('useFolderGridNav', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('appends the child folder segment and normalizes backslashes on handleNavigate', () => {
    const { result } = renderHook(() =>
      useFolderGridNav({
        currentPath: ['Characters', 'Raiden'],
        explorerSubPath: 'Characters\\Raiden',
        selectedObjectFolderPath: null,
      }),
    );

    result.current.handleNavigate('DISABLED VariantA');

    expect(mockNavigateWorkspaceExplorer).toHaveBeenCalledWith(
      ['Characters', 'Raiden', 'DISABLED VariantA'],
      'Characters/Raiden/DISABLED VariantA',
    );
  });

  it('replaces the last segment instead of appending on handleNavigateToSibling', () => {
    const { result } = renderHook(() =>
      useFolderGridNav({
        currentPath: ['Characters', 'Aglaea'],
        explorerSubPath: 'Characters\\Aglaea',
        selectedObjectFolderPath: null,
      }),
    );

    result.current.handleNavigateToSibling('DISABLED Castorice');

    expect(mockNavigateWorkspaceExplorer).toHaveBeenCalledWith(
      ['Characters', 'DISABLED Castorice'],
      'Characters/DISABLED Castorice',
    );
  });

  it('handles breadcrumb clicks both with and without an active selected object path', () => {
    const { result: objectScoped } = renderHook(() =>
      useFolderGridNav({
        currentPath: ['Raiden', 'VariantPack', 'Alt'],
        explorerSubPath: 'Characters\\Raiden\\VariantPack\\Alt',
        selectedObjectFolderPath: 'Characters\\Raiden',
      }),
    );

    objectScoped.current.handleBreadcrumbClick(0);
    expect(mockFocusWorkspaceObject).toHaveBeenCalledWith('Characters\\Raiden');

    objectScoped.current.handleBreadcrumbClick(1);
    expect(mockNavigateWorkspaceExplorer).toHaveBeenCalledWith(
      ['Raiden', 'VariantPack'],
      'Characters/Raiden/VariantPack',
    );

    const { result: freeBrowse } = renderHook(() =>
      useFolderGridNav({
        currentPath: ['Characters', 'Raiden', 'Alt'],
        explorerSubPath: 'Characters\\Raiden\\Alt',
        selectedObjectFolderPath: null,
      }),
    );

    freeBrowse.current.handleBreadcrumbClick(0);
    expect(mockNavigateWorkspaceExplorer).toHaveBeenLastCalledWith(['Characters'], 'Characters');
  });
});
