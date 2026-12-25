import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import { openBulkModStudioModal } from '@/features/mod-studio';
import { resolvePreviewVariantUrl, useThumbnail } from '@/entities/mod';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatWorkspaceWarning } from '@/features/workspace-runtime';
import { buildWorkspaceSwitchPolicy } from '@/features/workspace-runtime';
import { maskWorkspaceNodeCapabilities } from '@/features/workspace-runtime';
import { getFolderTypeChip } from '../utils/FolderTypeChip';
import type { WorkspaceExplorerNode } from '@/entities/workspace';

interface FolderNodeBulkHandlers {
  onBulkToggle?: (enable: boolean) => void;
  onBulkDelete?: () => void;
  onBulkTag?: () => void;
  onBulkFavorite?: (favorite: boolean) => void;
  onBulkSafe?: (safe: boolean) => void;
  onBulkPin?: (pin: boolean) => void;
  onBulkMoveToObject?: () => void;
}

interface UseFolderNodeViewOptions {
  node: WorkspaceExplorerNode;
  variant: 'card' | 'row';
  isSelected: boolean;
  selectionSize: number;
  mutationsDisabled: boolean;
  isLockedByParent?: boolean;
  pendingDesiredEnabled?: boolean;
  toggleSelection: (id: string, multi: boolean, isShift?: boolean) => void;
  onActivate?: (path: string) => void;
  bulk: FolderNodeBulkHandlers;
}

/**
 * useFolderNodeView — shared setup for FolderCard and FolderListRow: type chip,
 * capability masking, switch policy, lazy thumbnail with error/loaded reset,
 * bulk context-menu props, and the click/selection handler. The components keep
 * only their JSX differences.
 */
export function useFolderNodeView({
  node,
  variant,
  isSelected,
  selectionSize,
  mutationsDisabled,
  isLockedByParent = false,
  pendingDesiredEnabled,
  toggleSelection,
  onActivate,
  bulk,
}: UseFolderNodeViewOptions) {
  const { t } = useTranslation(['grid', 'common']);
  const typeChip = isLockedByParent ? null : getFolderTypeChip(node.type_chip, t, variant);
  const actionNode = useMemo(
    () => maskWorkspaceNodeCapabilities(node, mutationsDisabled),
    [node, mutationsDisabled],
  );
  const primaryWarningText = formatWorkspaceWarning(t, node.primary_warning);
  const switchPolicy = useMemo(() => buildWorkspaceSwitchPolicy(t, node), [node, t]);
  const displayedSwitchPolicy = useMemo(
    () =>
      pendingDesiredEnabled === undefined
        ? switchPolicy
        : {
            ...switchPolicy,
            checked: pendingDesiredEnabled,
            label: switchPolicy.blocked
              ? switchPolicy.label
              : t(pendingDesiredEnabled ? 'common:status.enabled' : 'common:status.disabled'),
          },
    [pendingDesiredEnabled, switchPolicy, t],
  );

  // Lazy thumbnail: resolved per-node via separate backend command
  const activeGameId = useAppStore((state) => state.activeGameId);
  const { activeGame } = useActiveGame();
  const supportsGlossySkin =
    activeGame?.game_type === 0 ||
    activeGame?.game_type === 1 ||
    activeGame?.game_type === 3 ||
    activeGame?.game_type === 5;
  const { settings } = useSettings();
  const isSafeModeActive = Boolean(
    activeGameId && settings?.safety?.runtime_safe_mode_by_game?.[activeGameId],
  );
  const isHiddenByMask =
    isSafeModeActive && (!node.is_safety_classified || !node.is_safe || node.contains_unsafe_mods);
  const shouldResolveThumbnail =
    node.is_directory !== false &&
    node.display_mode !== 'internal_assets' &&
    !node.conflict_group_id;
  const {
    data: thumbnailPath,
    isLoading: thumbLoading,
    dataUpdatedAt: thumbUpdatedAt = 0,
  } = useThumbnail(activeGameId || '', node.path, shouldResolveThumbnail);
  const [imgError, setImgError] = useState(false);
  const [imgLoaded, setImgLoaded] = useState(false);

  // Reset image state when the thumbnail path or query update timestamp changes
  // (e.g. after in-place file replacement returning the same path).
  const thumbStateKey = `${thumbnailPath ?? ''}:${thumbUpdatedAt}`;
  const [prevThumbStateKey, setPrevThumbStateKey] = useState(thumbStateKey);
  if (thumbStateKey !== prevThumbStateKey) {
    setPrevThumbStateKey(thumbStateKey);
    setImgError(false);
    setImgLoaded(false);
  }

  const thumbnailSrc = thumbnailPath && !imgError ? thumbnailPath : null;
  const [censorVariantUrl, setCensorVariantUrl] = useState<string | null>(null);

  useEffect(() => {
    if (
      !isHiddenByMask ||
      !activeGameId ||
      !shouldResolveThumbnail ||
      typeof commands.getModThumbnail !== 'function'
    ) {
      setCensorVariantUrl(null);
      return;
    }
    let active = true;
    void commands
      .getModThumbnail(activeGameId, node.path)
      .then((rawPath) => {
        if (!active || !rawPath) return null;
        return resolvePreviewVariantUrl(activeGameId, node.path, rawPath, 'censor');
      })
      .then((url) => {
        if (active) setCensorVariantUrl(url ?? null);
      })
      .catch(() => {
        if (active) setCensorVariantUrl(null);
      });
    return () => {
      active = false;
    };
  }, [activeGameId, isHiddenByMask, node.path, shouldResolveThumbnail]);
  const isBulkSelection =
    isSelected && selectionSize > 1 && useAppStore.getState().activePane === 'folderGrid';
  const bulkMenuProps = {
    count: selectionSize,
    onToggle: mutationsDisabled ? undefined : bulk.onBulkToggle,
    onDelete: mutationsDisabled ? undefined : bulk.onBulkDelete,
    onTag: mutationsDisabled ? undefined : bulk.onBulkTag,
    onFavorite: mutationsDisabled ? undefined : bulk.onBulkFavorite,
    onSafe: mutationsDisabled ? undefined : bulk.onBulkSafe,
    onPin: mutationsDisabled ? undefined : bulk.onBulkPin,
    onMoveToObject: mutationsDisabled ? undefined : bulk.onBulkMoveToObject,
    onGlossySkin:
      !mutationsDisabled && activeGameId && supportsGlossySkin
        ? () => {
            const selected = Array.from(useAppStore.getState().gridSelection);
            const targets = selected.map((folderPath) => {
              const parts = folderPath.split(/[\\/]/).filter(Boolean);
              return {
                gameId: activeGameId,
                folderPath,
                folderName: parts[parts.length - 1] ?? folderPath,
              };
            });
            openBulkModStudioModal(targets);
          }
        : undefined,
  };

  const handleClick = (e: React.MouseEvent) => {
    if (node.display_mode === 'internal_assets') {
      return;
    }

    if (e.ctrlKey || e.shiftKey) {
      toggleSelection(node.path, true, e.shiftKey);
    } else {
      onActivate?.(node.path);
    }
  };

  return {
    t,
    typeChip,
    actionNode,
    primaryWarningText,
    switchPolicy,
    displayedSwitchPolicy,
    thumbnailSrc,
    censorVariantUrl,
    isHiddenByMask,
    thumbLoading,
    imgError,
    setImgError,
    imgLoaded,
    setImgLoaded,
    isBulkSelection,
    bulkMenuProps,
    handleClick,
  };
}
