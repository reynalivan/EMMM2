import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useFileDrop, type DragPosition } from '../../../shared/lib/hooks/useFileDrop';
import { useDragAutoScroll } from '../../../shared/lib/hooks/useDragAutoScroll';
import { commands } from '../../../shared/api/tauri/bindings';
import { openImportBatchWizard } from '@/features/import-batches';
import { useImportModPreviewFromUrl, useUpdateModThumbnail } from '@/features/mod-runtime';
import { pathsEqual, pathStartsWith } from '@/shared/lib/pathKey';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

const COVER_IMAGE_EXTENSIONS = /\.(png|jpe?g|webp|gif)$/i;

export function isSingleCoverImagePath(paths: string[]): boolean {
  return paths.length === 1 && COVER_IMAGE_EXTENSIONS.test(paths[0] ?? '');
}

function findFolderDropTargetPath(
  position: DragPosition,
  container: HTMLElement | null,
): string | null {
  if (!container || typeof document === 'undefined' || !document.elementFromPoint) {
    return null;
  }
  const hit = document.elementFromPoint(position.x, position.y);
  const card = hit?.closest<HTMLElement>('[data-folder-drop-path]');
  if (!card || !container.contains(card)) {
    return null;
  }
  return card.dataset.folderDropPath || null;
}

interface FolderGridImportOptions {
  parentRef: React.RefObject<HTMLDivElement | null>;
  dropTargetRef: React.RefObject<HTMLDivElement | null>;
  activeGameId: string | undefined;
  activeModPath: string | undefined;
  selectedObjectFolderPath: string | null;
  explorerSubPath: string | undefined;
}

export function useFolderGridImport({
  parentRef,
  dropTargetRef,
  activeGameId,
  activeModPath,
  selectedObjectFolderPath,
  explorerSubPath,
}: FolderGridImportOptions) {
  const { t } = useTranslation(['common', 'preview']);
  const updateModThumbnail = useUpdateModThumbnail();
  const importModPreviewFromUrl = useImportModPreviewFromUrl();
  const activeGameIdRef = useRef(activeGameId);
  const draggedPathsRef = useRef<string[]>([]);
  const [hoveredImageTargetPath, setHoveredImageTargetPath] = useState<string | null>(null);
  useEffect(() => {
    activeGameIdRef.current = activeGameId;
  }, [activeGameId]);

  const handleImportFiles = useCallback(
    async (paths: string[]) => {
      if (!activeGameId || !activeModPath || paths.length === 0) return;

      try {
        let targetObjectId: string | null = null;
        if (selectedObjectFolderPath) {
          const page = await commands.getObjectsCmd({
            game_id: activeGameId,
            search_query: null,
            object_type: null,
            meta_filters: null,
            sort_by: null,
            status_filter: null,
            has_updates_only: null,
          });
          if (activeGameIdRef.current !== activeGameId) return;
          const normalizedRoot = activeModPath.replace(/[\\/]+$/, '');
          for (const object of page.objects) {
            const relativeFolder = object.folder_path.replace(/^[\\/]+/, '');
            const absolutePath = `${normalizedRoot}/${relativeFolder}`;
            if (
              pathsEqual(selectedObjectFolderPath, object.folder_path) ||
              pathsEqual(selectedObjectFolderPath, absolutePath)
            ) {
              targetObjectId = object.id;
              break;
            }
          }
        }

        let targetSubpath: string | null = null;
        if (targetObjectId && selectedObjectFolderPath && explorerSubPath) {
          if (!pathStartsWith(selectedObjectFolderPath, explorerSubPath)) {
            throw new Error(t('errors.import_location_changed'));
          }
          const rootSegments = selectedObjectFolderPath.split(/[\\/]+/).filter(Boolean);
          targetSubpath =
            explorerSubPath
              .split(/[\\/]+/)
              .filter(Boolean)
              .slice(rootSegments.length)
              .join('/') || null;
        }

        openImportBatchWizard({
          kind: 'sources',
          gameId: activeGameId,
          flow: targetObjectId ? 'specific_import' : 'auto_import',
          targetMode: targetObjectId ? 'specific' : 'auto',
          targetObjectId,
          targetSubpath,
          paths,
        });
      } catch (error) {
        toast.error(formatAppError(error));
      }
    },
    [activeGameId, activeModPath, explorerSubPath, selectedObjectFolderPath, t],
  );

  const runCoverMutation = useCallback(
    async (task: () => Promise<unknown>) => {
      if (!activeGameId || activeGameIdRef.current !== activeGameId) return;
      try {
        await task();
        if (activeGameIdRef.current !== activeGameId) return;
        toast.success(t('preview:gallery.menu.thumbnail_imported'));
      } catch (error) {
        if (activeGameIdRef.current !== activeGameId) return;
        toast.error(t('preview:gallery.import_error', { error: formatAppError(error) }));
      }
    },
    [activeGameId, t],
  );

  const handleDropCoverImage = useCallback(
    async (folderPath: string, sourcePath: string) => {
      if (!activeGameId) return;
      await runCoverMutation(() =>
        updateModThumbnail.mutateAsync({
          gameId: activeGameId,
          folderPath,
          sourcePath,
        }),
      );
    },
    [activeGameId, runCoverMutation, updateModThumbnail],
  );

  const handleDropCoverImageUrl = useCallback(
    async (folderPath: string, objectName: string, imageUrl: string) => {
      if (!activeGameId) return;
      await runCoverMutation(() =>
        importModPreviewFromUrl.mutateAsync({
          gameId: activeGameId,
          folderPath,
          objectName,
          imageUrl,
        }),
      );
    },
    [activeGameId, importModPreviewFromUrl, runCoverMutation],
  );

  const handleDragEnter = useCallback(
    (paths: string[], position: DragPosition) => {
      draggedPathsRef.current = paths;
      if (!isSingleCoverImagePath(paths)) {
        setHoveredImageTargetPath(null);
        return;
      }
      setHoveredImageTargetPath(findFolderDropTargetPath(position, dropTargetRef.current));
    },
    [dropTargetRef],
  );

  const handleDragOver = useCallback(
    (position: DragPosition) => {
      if (!isSingleCoverImagePath(draggedPathsRef.current)) {
        setHoveredImageTargetPath(null);
        return;
      }
      setHoveredImageTargetPath(findFolderDropTargetPath(position, dropTargetRef.current));
    },
    [dropTargetRef],
  );

  const handleDragStateChange = useCallback((dragging: boolean) => {
    if (!dragging) {
      draggedPathsRef.current = [];
      setHoveredImageTargetPath(null);
    }
  }, []);

  const handleNativeDrop = useCallback(
    async (paths: string[], position: DragPosition) => {
      const container = dropTargetRef.current;
      draggedPathsRef.current = [];
      setHoveredImageTargetPath(null);
      if (!container) return;
      const bounds = container.getBoundingClientRect();
      if (
        position.x < bounds.left ||
        position.x >= bounds.right ||
        position.y < bounds.top ||
        position.y >= bounds.bottom
      )
        return;
      if (isSingleCoverImagePath(paths)) {
        const targetFolderPath = findFolderDropTargetPath(position, container);
        if (targetFolderPath) {
          await handleDropCoverImage(targetFolderPath, paths[0]);
          return;
        }
      }
      try {
        await handleImportFiles(paths);
      } catch (error) {
        toast.error(formatAppError(error));
      }
    },
    [handleDropCoverImage, handleImportFiles, dropTargetRef],
  );
  const { isDragging, dragPosition } = useFileDrop({
    onDrop: handleNativeDrop,
    onDragEnter: handleDragEnter,
    onDragOver: handleDragOver,
    onDragStateChange: handleDragStateChange,
  });
  useDragAutoScroll({ containerRef: parentRef, dragPosition });

  return {
    isDragging,
    hoveredImageTargetPath,
    handleImportFiles,
    handleDropCoverImageUrl,
  };
}
