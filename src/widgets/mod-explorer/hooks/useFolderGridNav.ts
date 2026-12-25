/**
 * useFolderGridNav — Navigation logic extracted from useFolderGrid.
 *
 * Handles: breadcrumb navigation, deep folder entry, goHome, sort toggling.
 */

import { useCallback } from 'react';
import { focusWorkspaceObject, navigateWorkspaceExplorer } from '@/features/workspace-runtime';

function splitSubPathSegments(path: string | undefined): string[] {
  return path ? path.split(/[\\/]/).filter(Boolean) : [];
}

interface FolderGridNavOptions {
  currentPath: string[];
  explorerSubPath?: string;
  selectedObjectFolderPath: string | null;
}

export function useFolderGridNav({
  currentPath,
  explorerSubPath,
  selectedObjectFolderPath,
}: FolderGridNavOptions) {
  const handleNavigate = useCallback(
    (folderName: string) => {
      const normalizedSubPath = splitSubPathSegments(explorerSubPath).join('/');
      const newPath = [...currentPath, folderName];
      const newSubPath = normalizedSubPath ? `${normalizedSubPath}/${folderName}` : folderName;
      navigateWorkspaceExplorer(newPath, newSubPath);
    },
    [currentPath, explorerSubPath],
  );

  const handleNavigateToSibling = useCallback(
    (folderName: string) => {
      const newPath =
        currentPath.length > 0 ? [...currentPath.slice(0, -1), folderName] : [folderName];
      const subSegments = splitSubPathSegments(explorerSubPath);
      const nextSubPath =
        subSegments.length > 0 ? [...subSegments.slice(0, -1), folderName].join('/') : folderName;
      navigateWorkspaceExplorer(newPath, nextSubPath);
    },
    [currentPath, explorerSubPath],
  );

  const handleBreadcrumbClick = useCallback(
    (index: number) => {
      // If object is selected, we cannot navigate ABOVE the object level (index 0).
      // The Object Name is always at index 0 in this mode.
      if (selectedObjectFolderPath && index < 0) return;

      const newPath = currentPath.slice(0, index + 1);
      const normalizedObjectPath = splitSubPathSegments(selectedObjectFolderPath ?? undefined).join(
        '/',
      );

      if (normalizedObjectPath) {
        if (index <= 0) {
          focusWorkspaceObject(selectedObjectFolderPath!);
          return;
        }
        const nestedSegments = newPath.slice(1);
        const nextSubPath =
          nestedSegments.length > 0
            ? `${normalizedObjectPath}/${nestedSegments.join('/')}`
            : normalizedObjectPath;
        navigateWorkspaceExplorer(newPath, nextSubPath);
        return;
      }

      if (!explorerSubPath) {
        navigateWorkspaceExplorer(newPath, undefined);
        return;
      }

      const subSegments = splitSubPathSegments(explorerSubPath);
      const keepCount = index + 1;
      const truncated = subSegments.slice(0, keepCount);
      navigateWorkspaceExplorer(newPath, truncated.length > 0 ? truncated.join('/') : undefined);
    },
    [currentPath, explorerSubPath, selectedObjectFolderPath],
  );

  const handleGoHome = useCallback(() => {
    if (selectedObjectFolderPath) {
      focusWorkspaceObject(selectedObjectFolderPath);
      return;
    }

    navigateWorkspaceExplorer([], undefined);
  }, [selectedObjectFolderPath]);

  return {
    handleNavigate,
    handleNavigateToSibling,
    handleBreadcrumbClick,
    handleGoHome,
  };
}
