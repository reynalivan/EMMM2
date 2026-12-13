import { useEffect, useRef } from 'react';
import { useForm } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';
import { useQuery } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { useUpdateObject } from '@/features/workspace-runtime';
import {
  useDeleteModThumbnail,
  useRenameMod,
  useToggleModSafe,
  useUpdateModCategory,
  useUpdateModInfo,
  useUpdateModThumbnail,
} from '@/features/mod-runtime';
import { type JsonValue, type ModFolder, type ObjectSummary } from '@/entities/game-object';
import { useActiveGame } from '@/entities/game';
import { formatAppError } from '@/shared/lib/appError';
import {
  buildEditMetadataPayloads,
  buildEditObjectFormDefaults,
  DEFAULT_EDIT_OBJECT_VALUES,
  type EditObjectFormData,
  type EditObjectFullDetails,
  schema,
} from './editObjectFormHelpers';

export { schema, type EditObjectFormData } from './editObjectFormHelpers';

export function useEditObjectForm(
  open: boolean,
  object: ObjectSummary | ModFolder | null,
  onClose: () => void,
  selectedThumbnailPath: string | null,
  thumbnailAction: 'keep' | 'update' | 'delete',
) {
  const { activeGame } = useActiveGame();

  // Mutations
  const updateObject = useUpdateObject();
  const renameMod = useRenameMod();
  const updateCategory = useUpdateModCategory();
  const updateThumbnail = useUpdateModThumbnail();
  const deleteThumbnail = useDeleteModThumbnail();
  const updateInfo = useUpdateModInfo();
  const toggleSafety = useToggleModSafe();

  const isPending =
    updateObject.isPending ||
    renameMod.isPending ||
    updateCategory.isPending ||
    updateThumbnail.isPending ||
    deleteThumbnail.isPending ||
    updateInfo.isPending ||
    toggleSafety.isPending;

  // Detect type
  const isFolder = Boolean(object && 'path' in object);
  const isObject = !!(object && 'id' in object && !('path' in object));

  // Fetch full details
  const {
    data: fullDetails,
    isLoading: isLoadingDetails,
    isError: isDetailsError,
  } = useQuery<EditObjectFullDetails>({
    queryKey: [
      'edit-details',
      activeGame?.id ?? null,
      object ? (isFolder ? (object as ModFolder).path : (object as ObjectSummary).id) : 'null',
    ],
    queryFn: async () => {
      if (!object) return null;
      if (isFolder) {
        const folder = object as ModFolder;
        if (!activeGame?.id) return null;
        return {
          type: 'folder',
          data: await commands.readModInfo(activeGame.id, folder.path),
        };
      } else {
        const obj = object as ObjectSummary;
        return { type: 'object', data: await commands.getObject(obj.id) };
      }
    },
    enabled: !!open && !!object,
    staleTime: 0,
    retry: 1,
  });

  const committedFolderPathRef = useRef<{
    sourcePath: string;
    committedPath: string;
    committedName: string;
  } | null>(null);
  const form = useForm<EditObjectFormData>({
    resolver: zodResolver(schema),
    defaultValues: DEFAULT_EDIT_OBJECT_VALUES,
  });

  // Reset transient folder commit ref when modal closes
  useEffect(() => {
    if (!open) {
      committedFolderPathRef.current = null;
    }
  }, [open]);

  // Reset form when object changes or full details loaded (or query errored)
  useEffect(() => {
    if (!object || isLoadingDetails) return;
    // Wait until query has settled (success or error)
    if (!fullDetails && !isDetailsError) return;

    form.reset(buildEditObjectFormDefaults(object, fullDetails, isFolder, isObject));
  }, [object, fullDetails, isFolder, isObject, form, isLoadingDetails, isDetailsError]);

  const handleSubmit = (event?: Parameters<ReturnType<typeof form.handleSubmit>>[0]) =>
    form.handleSubmit(async (data) => {
      const gameId = activeGame?.id;
      try {
        const { finalMeta, metaStrings } = buildEditMetadataPayloads(data);

        if (isObject) {
          const obj = object as ObjectSummary;

          await updateObject.mutateAsync({
            id: obj.id,
            updates: {
              name: data.name,
              object_type: data.object_type,
              randomizer_mode: data.randomizer_mode,
              sub_category: data.sub_category || undefined,
              is_auto_sync: data.is_auto_sync,
              hash_db: data.hash_db ? JSON.parse(data.hash_db) : null,
              custom_skins: data.custom_skins ? JSON.parse(data.custom_skins) : null,
              metadata: finalMeta as JsonValue,
              tags: data.tags || [],
              thumbnail_path:
                thumbnailAction === 'update'
                  ? (selectedThumbnailPath ?? undefined)
                  : thumbnailAction === 'delete'
                    ? null
                    : undefined,
            },
          });
        } else if (isFolder) {
          const folder = object as ModFolder;
          const activeSession =
            committedFolderPathRef.current?.sourcePath === folder.path
              ? committedFolderPathRef.current
              : null;
          let currentPath = activeSession?.committedPath ?? folder.path;
          const currentName = activeSession?.committedName ?? folder.name;

          // 1. Rename — capture new path to avoid stale reference on partial-save retries
          if (data.name !== currentName) {
            if (!gameId) throw new Error('No active game selected');
            const result = await renameMod.mutateAsync({
              folderPath: currentPath,
              newName: data.name,
              gameId,
            });
            currentPath = result.new_path;
            committedFolderPathRef.current = {
              sourcePath: folder.path,
              committedPath: result.new_path,
              committedName: result.new_name,
            };
          }

          // 2. Category
          if (gameId && data.object_type) {
            await updateCategory.mutateAsync({
              gameId,
              folderPath: currentPath,
              category: data.object_type,
            });
          }

          // 3. Thumbnail
          if (thumbnailAction === 'update' && selectedThumbnailPath) {
            if (!gameId) throw new Error('No active game selected');
            await updateThumbnail.mutateAsync({
              gameId,
              folderPath: currentPath,
              sourcePath: selectedThumbnailPath,
            });
          } else if (thumbnailAction === 'delete') {
            if (!gameId) throw new Error('No active game selected');
            await deleteThumbnail.mutateAsync({ gameId, folderPath: currentPath });
          }

          // 4. Metadata and AutoSync. Safety has its own DB+disk operation.
          if (!gameId) throw new Error('No active game selected');
          await updateInfo.mutateAsync({
            gameId,
            folderPath: currentPath,
            update: {
              is_auto_sync: data.is_auto_sync,
              metadata: metaStrings,
            },
          });
          if (data.is_safe !== folder.is_safe) {
            if (!gameId) throw new Error('No active game selected');
            await toggleSafety.mutateAsync({
              gameId,
              folderPath: currentPath,
              safe: data.is_safe,
            });
          }
        }
        onClose();
      } catch (e) {
        console.error('Save failed:', e);
        form.setError('root', { message: formatAppError(e) });
      }
    })(event);

  return {
    form,
    isPending,
    isLoadingDetails,
    handleSubmit,
    isFolder,
    isObject,
  };
}
