import { formatAppError } from '../../../shared/lib/appError';
import { useCallback } from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../shared/api/tauri/bindings';
import type { ExternalCodeEditor } from '@/shared/api/tauri/bindings.gen';
import { usePasteThumbnail, useUpdateModThumbnail } from '../hooks/useFolderMutations';
import { useActiveGame } from '@/entities/game';
import { toast } from '@/shared/ui/toast';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { readClipboardRasterImage } from '@/shared/lib/imageClipboard';

export function useModContextMenuActions(folder: WorkspaceExplorerNode) {
  const { t } = useTranslation(['grid', 'preview', 'common']);
  const { activeGame } = useActiveGame();
  const pasteThumbnail = usePasteThumbnail();
  const updateModThumbnail = useUpdateModThumbnail();

  const openExplorer = useCallback(async () => {
    if (!activeGame?.id) {
      return;
    }

    try {
      await commands.openInExplorer(activeGame.id, folder.path);
    } catch (error) {
      toast.error(t('preview:errors.open_location_failed', { error: formatAppError(error) }));
    }
  }, [activeGame, folder.path, t]);

  const pasteThumbnailFromClipboard = useCallback(async () => {
    const folderPath = folder.path;
    const gameId = activeGame?.id;
    if (!gameId) {
      toast.warning(t('preview:empty.no_mod_selected'));
      return;
    }
    if (!navigator.clipboard?.read) {
      toast.error(t('common:errors.clipboard_not_supported'));
      return;
    }

    try {
      const pasted = await readClipboardRasterImage();
      if (!pasted) {
        toast.warning(t('preview:gallery.no_image_in_clipboard'));
        return;
      }

      await pasteThumbnail.mutateAsync({
        folderPath,
        imageData: pasted.bytes,
        gameId,
      });
      toast.success(t('preview:gallery.thumbnail_pasted'));
    } catch (error) {
      toast.error(t('preview:gallery.paste_error', { error: formatAppError(error) }));
    }
  }, [activeGame?.id, folder.path, pasteThumbnail, t]);

  const importThumbnail = useCallback(async () => {
    const folderPath = folder.path;
    const gameId = activeGame?.id;
    if (!gameId) {
      toast.warning(t('preview:empty.no_mod_selected'));
      return;
    }
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
      });

      if (!selected || typeof selected !== 'string') {
        return;
      }

      await updateModThumbnail.mutateAsync({
        folderPath,
        sourcePath: selected,
        gameId,
      });
      toast.success(t('preview:gallery.menu.thumbnail_imported'));
    } catch (error) {
      toast.error(t('preview:gallery.import_error', { error: formatAppError(error) }));
    }
  }, [activeGame?.id, folder.path, t, updateModThumbnail]);

  const openCodeEditor = useCallback(
    async (editor: ExternalCodeEditor) => {
      if (!activeGame?.id) {
        return;
      }

      try {
        await commands.openInCodeEditor(activeGame.id, folder.path, editor);
      } catch (error) {
        toast.error(t('grid:context.open_code_editor_failed', { error: formatAppError(error) }));
      }
    },
    [activeGame, folder.path, t],
  );

  return {
    openExplorer,
    openCodeEditor,
    pasteThumbnailFromClipboard,
    importThumbnail,
  };
}
