import { formatAppError } from '../../../shared/lib/appError';
import { useCallback, useEffect, useRef, useState } from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { folderThumbnailInvalidationKeys } from '@/entities/mod';
import { readClipboardRasterImage, readRasterImageBytes } from '@/shared/lib/imageClipboard';
import { readClipboardImageUrl } from '@/shared/lib/imageUrlClipboard';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { publishWorkspaceIntent } from '@/features/workspace-runtime';
import type { WorkspaceExplorerNode } from '@/entities/workspace';

interface PreviewMutationLike<TInput> {
  isPending: boolean;
  mutateAsync: (input: TInput) => Promise<unknown>;
}

interface UsePreviewActionsOptions {
  activeGameId: string | null;
  activePath: string | null;
  selectedFolder: WorkspaceExplorerNode | null;
  images: string[];
  currentImagePath: string | null;
  setCurrentImageIndex: React.Dispatch<React.SetStateAction<number>>;
  savePreviewImage: PreviewMutationLike<{
    gameId: string;
    folderPath: string;
    objectName: string;
    imageData: number[];
  }>;
  removePreviewImage: PreviewMutationLike<{
    gameId?: string;
    folderPath: string;
    imagePath: string;
  }>;
  clearPreviewImages: PreviewMutationLike<{
    gameId?: string;
    folderPath: string;
  }>;
  restorePreviewImage: PreviewMutationLike<{
    gameId?: string;
    folderPath: string;
    imagePath: string;
  }>;
}

interface PreviewImageTarget {
  gameId: string;
  folderPath: string;
  objectName: string;
}

export function usePreviewActions({
  activeGameId,
  activePath,
  selectedFolder,
  images,
  currentImagePath,
  setCurrentImageIndex,
  savePreviewImage,
  removePreviewImage,
  clearPreviewImages,
  restorePreviewImage,
}: UsePreviewActionsOptions) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const [isPromotingThumbnail, setIsPromotingThumbnail] = useState(false);
  const [isImportingUrl, setIsImportingUrl] = useState(false);
  const importInputElementRef = useRef<HTMLInputElement | null>(null);
  const pendingImportTargetRef = useRef<PreviewImageTarget | null>(null);
  const selectionRef = useRef({ activeGameId, activePath });
  useEffect(() => {
    selectionRef.current = { activeGameId, activePath };
  }, [activeGameId, activePath]);
  const [confirmRemoveOpen, setConfirmRemoveOpen] = useState(false);
  const [confirmClearOpen, setConfirmClearOpen] = useState(false);

  const handleImportInputCancel = useCallback(() => {
    pendingImportTargetRef.current = null;
  }, []);
  const importInputRef = useCallback(
    (input: HTMLInputElement | null) => {
      const previousInput = importInputElementRef.current;
      previousInput?.removeEventListener('cancel', handleImportInputCancel);
      importInputElementRef.current = input;
      input?.addEventListener('cancel', handleImportInputCancel);
    },
    [handleImportInputCancel],
  );

  const saveImageBytes = useCallback(
    async (bytes: number[], target?: PreviewImageTarget) => {
      const saveTarget =
        target ??
        (activePath && activeGameId
          ? {
              gameId: activeGameId,
              folderPath: activePath,
              objectName: selectedFolder?.name ?? 'mod',
            }
          : null);
      if (!saveTarget) {
        toast.warning(t('preview:empty.no_mod_selected'));
        return;
      }

      await savePreviewImage.mutateAsync({
        ...saveTarget,
        imageData: bytes,
      });
      if (
        selectionRef.current.activeGameId === saveTarget.gameId &&
        selectionRef.current.activePath === saveTarget.folderPath
      ) {
        setCurrentImageIndex(0);
      }
    },
    [activeGameId, activePath, savePreviewImage, selectedFolder, setCurrentImageIndex, t],
  );

  const importImageFromUrl = useCallback(
    async (imageUrl: string, target?: PreviewImageTarget) => {
      const saveTarget =
        target ??
        (activePath && activeGameId
          ? {
              gameId: activeGameId,
              folderPath: activePath,
              objectName: selectedFolder?.name ?? 'mod',
            }
          : null);
      if (!saveTarget) {
        toast.warning(t('preview:empty.no_mod_selected'));
        return;
      }
      setIsImportingUrl(true);
      try {
        await commands.importModPreviewFromUrl(
          saveTarget.gameId,
          saveTarget.folderPath,
          saveTarget.objectName,
          imageUrl,
        );
        void publishQueryInvalidations(
          queryClient,
          [...folderThumbnailInvalidationKeys(saveTarget.folderPath, saveTarget.gameId)],
          'active',
        );
        if (
          selectionRef.current.activeGameId === saveTarget.gameId &&
          selectionRef.current.activePath === saveTarget.folderPath
        ) {
          setCurrentImageIndex(0);
        }
      } catch (error) {
        toast.error(t('preview:gallery.import_error', { error: formatAppError(error) }));
      } finally {
        setIsImportingUrl(false);
      }
    },
    [activeGameId, activePath, queryClient, selectedFolder, setCurrentImageIndex, t],
  );

  const handleDropFiles = useCallback(
    async (files: FileList) => {
      if (!activePath || !activeGameId) {
        toast.warning(t('preview:empty.no_mod_selected'));
        return;
      }
      const target: PreviewImageTarget = {
        gameId: activeGameId,
        folderPath: activePath,
        objectName: selectedFolder?.name ?? 'mod',
      };
      for (const file of Array.from(files)) {
        if (!file.type.startsWith('image/')) continue;
        try {
          const bytes = await readRasterImageBytes(file);
          await saveImageBytes(bytes, target);
        } catch (error) {
          toast.error(t('preview:gallery.import_error', { error: formatAppError(error) }));
        }
      }
    },
    [activeGameId, activePath, saveImageBytes, selectedFolder, t],
  );

  const pasteThumbnailFromClipboard = useCallback(async () => {
    if (!activePath || !activeGameId) {
      toast.warning(t('preview:empty.no_mod_selected'));
      return;
    }
    const target: PreviewImageTarget = {
      gameId: activeGameId,
      folderPath: activePath,
      objectName: selectedFolder?.name ?? 'mod',
    };
    if (savePreviewImage.isPending || isImportingUrl) {
      return;
    }

    try {
      if (typeof navigator.clipboard?.read === 'function') {
        const pasted = await readClipboardRasterImage();
        if (pasted) {
          await saveImageBytes(pasted.bytes, target);
          return;
        }
      }
      const imageUrl = await readClipboardImageUrl();
      if (imageUrl) {
        await importImageFromUrl(imageUrl, target);
        return;
      }
      if (!navigator.clipboard) {
        toast.error(t('common:errors.clipboard_not_supported'));
        return;
      }
      toast.warning(t('preview:gallery.no_image_in_clipboard'));
    } catch (error) {
      toast.error(t('preview:gallery.paste_error', { error: formatAppError(error) }));
    }
  }, [
    activeGameId,
    activePath,
    importImageFromUrl,
    isImportingUrl,
    saveImageBytes,
    savePreviewImage.isPending,
    selectedFolder,
    t,
  ]);

  const triggerThumbnailImport = useCallback(() => {
    if (!activePath || !activeGameId) {
      toast.warning(t('preview:empty.no_mod_selected'));
      return;
    }

    pendingImportTargetRef.current = {
      gameId: activeGameId,
      folderPath: activePath,
      objectName: selectedFolder?.name ?? 'mod',
    };
    importInputElementRef.current?.click();
  }, [activeGameId, activePath, selectedFolder, t]);

  const handleImportInputChange = useCallback(
    async (event: React.ChangeEvent<HTMLInputElement>) => {
      const file = event.target.files?.[0];
      event.currentTarget.value = '';
      const target = pendingImportTargetRef.current;
      pendingImportTargetRef.current = null;

      if (!file || !target) {
        return;
      }

      try {
        const bytes = await readRasterImageBytes(file);
        await saveImageBytes(bytes, target);
      } catch (error) {
        toast.error(t('preview:gallery.import_error', { error: formatAppError(error) }));
      }
    },
    [saveImageBytes, t],
  );

  const requestRemoveCurrentImage = useCallback(() => {
    if (!currentImagePath) {
      toast.warning(t('preview:gallery.no_thumbnail_selected'));
      return;
    }

    setConfirmRemoveOpen(true);
  }, [currentImagePath, t]);

  const confirmRemoveCurrentImage = useCallback(async () => {
    setConfirmRemoveOpen(false);
    const targetGameId = activeGameId;
    const targetPath = activePath;
    const targetImagePath = currentImagePath;
    if (!targetPath || !targetImagePath) {
      return;
    }

    try {
      await removePreviewImage.mutateAsync({
        gameId: targetGameId ?? undefined,
        folderPath: targetPath,
        imagePath: targetImagePath,
      });
      if (
        selectionRef.current.activeGameId === targetGameId &&
        selectionRef.current.activePath === targetPath
      ) {
        setCurrentImageIndex((current) => Math.max(0, current - 1));
      }
      toast.success(t('preview:gallery.thumbnail_removed'));
    } catch (error) {
      toast.error(t('preview:gallery.remove_error', { error: formatAppError(error) }));
    }
  }, [activeGameId, activePath, currentImagePath, removePreviewImage, setCurrentImageIndex, t]);

  const requestClearAllImages = useCallback(() => {
    if (images.length === 0) {
      toast.warning(t('preview:gallery.no_thumbnails_to_clear'));
      return;
    }

    setConfirmClearOpen(true);
  }, [images.length, t]);

  const confirmClearAllImages = useCallback(async () => {
    setConfirmClearOpen(false);
    const targetGameId = activeGameId;
    const targetPath = activePath;
    if (!targetPath) {
      return;
    }

    try {
      await clearPreviewImages.mutateAsync({
        gameId: targetGameId ?? undefined,
        folderPath: targetPath,
      });
      if (
        selectionRef.current.activeGameId === targetGameId &&
        selectionRef.current.activePath === targetPath
      ) {
        setCurrentImageIndex(0);
      }
      toast.success(t('preview:gallery.all_thumbnails_cleared'));
    } catch (error) {
      toast.error(t('preview:gallery.clear_all_error', { error: formatAppError(error) }));
    }
  }, [activeGameId, activePath, clearPreviewImages, setCurrentImageIndex, t]);

  const restoreCurrentImage = useCallback(async () => {
    if (!activePath || !currentImagePath) return;
    try {
      await restorePreviewImage.mutateAsync({
        gameId: activeGameId ?? undefined,
        folderPath: activePath,
        imagePath: currentImagePath,
      });
      toast.success(t('preview:gallery.thumbnail_restored'));
    } catch (error) {
      toast.error(t('preview:gallery.restore_error', { error: formatAppError(error) }));
    }
  }, [activeGameId, activePath, currentImagePath, restorePreviewImage, t]);

  const setCurrentAsPrimaryThumbnail = useCallback(async () => {
    if (!activeGameId || !activePath || !currentImagePath || isPromotingThumbnail) {
      return;
    }
    setIsPromotingThumbnail(true);
    try {
      await commands.updateModThumbnail(activeGameId, activePath, currentImagePath);
      await publishQueryInvalidations(
        queryClient,
        [...folderThumbnailInvalidationKeys(activePath, activeGameId)],
        'active',
      );
      if (
        selectionRef.current.activeGameId === activeGameId &&
        selectionRef.current.activePath === activePath
      ) {
        setCurrentImageIndex(0);
      }
      toast.success(t('preview:gallery.thumbnail_promoted'));
    } catch (error) {
      toast.error(t('preview:gallery.promote_error', { error: formatAppError(error) }));
    } finally {
      setIsPromotingThumbnail(false);
    }
  }, [
    activeGameId,
    activePath,
    currentImagePath,
    isPromotingThumbnail,
    queryClient,
    setCurrentImageIndex,
    t,
  ]);

  const requestImportArchives = useCallback(async () => {
    const selected = await openDialog({
      multiple: true,
      filters: [{ name: 'Archives', extensions: ['zip', 'rar', '7z'] }],
    });
    if (!selected || !Array.isArray(selected) || selected.length === 0) {
      return;
    }

    publishWorkspaceIntent({
      type: 'autoOrganizePaths',
      paths: selected,
    });
  }, []);

  const requestImportFolders = useCallback(async () => {
    const selected = await openDialog({
      multiple: true,
      directory: true,
    });
    if (!selected || !Array.isArray(selected) || selected.length === 0) {
      return;
    }

    publishWorkspaceIntent({
      type: 'autoOrganizePaths',
      paths: selected,
    });
  }, []);

  const openCurrentLocation = useCallback(async () => {
    if (!activePath) {
      toast.warning(t('preview:empty.no_mod_selected'));
      return;
    }

    try {
      if (activeGameId) {
        await commands.openInExplorer(activeGameId, activePath);
      }
    } catch (error) {
      toast.error(t('preview:errors.open_location_failed', { error: formatAppError(error) }));
    }
  }, [activeGameId, activePath, t]);

  return {
    importInputRef,
    confirmRemoveOpen,
    confirmClearOpen,
    setConfirmRemoveOpen,
    setConfirmClearOpen,
    pasteThumbnailFromClipboard,
    importImageFromUrl,
    handleDropFiles,
    isImportingUrl,
    triggerThumbnailImport,
    handleImportInputChange,
    requestRemoveCurrentImage,
    confirmRemoveCurrentImage,
    requestClearAllImages,
    confirmClearAllImages,
    restoreCurrentImage,
    setCurrentAsPrimaryThumbnail,
    isPromotingThumbnail,
    requestImportArchives,
    requestImportFolders,
    openCurrentLocation,
  };
}
