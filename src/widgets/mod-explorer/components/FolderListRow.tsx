import { memo } from 'react';
import { Folder, File, Copy, AlertTriangle, ArrowUpCircle, Star } from 'lucide-react';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import BulkContextMenu from './BulkContextMenu';
import FolderCardContextMenu from './FolderCardContextMenu';

import { ContextMenu } from '../../../shared/ui/components/ui/ContextMenu';
import { formatWorkspaceReason } from '@/features/workspace-runtime';
import { WorkspaceSwitchControl } from '@/features/workspace-runtime';
import { WorkspaceSwitchLabel } from '@/features/workspace-runtime';
import { useFolderNodeView } from '../hooks/useFolderNodeView';
import { buildThumbnailCropStyle } from '@/shared/lib/thumbnailCrop';

interface FolderListRowProps {
  item: WorkspaceExplorerNode;
  isSelected: boolean;
  isActive?: boolean;
  onNavigate?: (folderName: string) => void;
  toggleSelection: (id: string, multi: boolean, isShift?: boolean) => void;
  onActivate?: (path: string) => void;
  onToggleEnabled?: (folder: WorkspaceExplorerNode) => void;
  onToggleFavorite?: (folder: ModFolder) => void;
  selectionSize?: number;
  onBulkToggle?: (enable: boolean) => void;
  onBulkDelete?: () => void;
  onBulkTag?: () => void;
  onBulkFavorite?: (favorite: boolean) => void;
  onBulkSafe?: (safe: boolean) => void;
  onBulkPin?: (pin: boolean) => void;
  onBulkMoveToObject?: () => void;
  onRename?: (folder: ModFolder) => void;
  onDelete?: (folder: ModFolder) => void;
  onOpenMoveDialog?: (folder: ModFolder) => void;
  onToggleSafe?: (folder: ModFolder) => void;
  onEnableOnlyThis?: (folder: ModFolder) => void;
  onSyncWithDb?: (folder: ModFolder) => void;
  onInspectConflicts?: (folder: WorkspaceExplorerNode) => void;
  hasConflict?: boolean;
  hasFolderNameConflict?: boolean;
  hasUpdate?: boolean;
  isLockedByParent?: boolean;
  /** The immediate desired state while a switch transaction is in flight. */
  pendingDesiredEnabled?: boolean;
  /** A switch for this folder is in flight; used for accessible busy state only. */
  isSwitchBusy?: boolean;
  mutationsDisabled?: boolean;
  switchDisabled?: boolean;
}

function FolderListRowInner({
  item,
  isSelected,
  isActive,
  onNavigate,
  toggleSelection,
  onActivate,
  onToggleEnabled,
  onToggleFavorite,
  selectionSize = 0,
  onBulkToggle,
  onBulkDelete,
  onBulkTag,
  onBulkFavorite,
  onBulkSafe,
  onBulkPin,
  onBulkMoveToObject,
  onRename,
  onDelete,
  onOpenMoveDialog,
  onToggleSafe,
  onEnableOnlyThis,
  onSyncWithDb,
  onInspectConflicts,
  hasConflict = false,
  hasFolderNameConflict = false,
  hasUpdate = false,
  isLockedByParent = false,
  pendingDesiredEnabled,
  isSwitchBusy = false,
  mutationsDisabled = false,
  switchDisabled = mutationsDisabled,
}: FolderListRowProps) {
  const {
    t,
    typeChip,
    actionNode: actionItem,
    primaryWarningText,
    displayedSwitchPolicy,
    thumbnailSrc,
    censorVariantUrl,
    isHiddenByMask,
    thumbLoading,
    setImgError,
    isBulkSelection,
    bulkMenuProps,
    handleClick,
  } = useFolderNodeView({
    node: item,
    variant: 'row',
    isSelected,
    selectionSize,
    mutationsDisabled,
    isLockedByParent,
    pendingDesiredEnabled,
    toggleSelection,
    onActivate,
    bulk: {
      onBulkToggle,
      onBulkDelete,
      onBulkTag,
      onBulkFavorite,
      onBulkSafe,
      onBulkPin,
      onBulkMoveToObject,
    },
  });
  const inactiveReasonText = formatWorkspaceReason(t, item.inactive_reason);
  const isConflictGroup = Boolean(hasFolderNameConflict && item.conflict_group_id);
  const canAcceptCoverDrop = !mutationsDisabled && !isConflictGroup;

  const handleContextClick = (_: React.MouseEvent) => {
    if (item.display_mode === 'internal_assets') {
      return;
    }

    // If we right click and it's NOT selected, select it (and clear others if no modifier)
    // Actually ContextMenu trigger handles visibility, but we want to ensure selection logic is visually consistent.
    // If user right clicks an unselected item, standard OS behavior is to select it.
    if (!isSelected) {
      toggleSelection(item.path, false);
    }
  };

  const handleDoubleClick = () => {
    if (hasFolderNameConflict && item.conflict_group_id) {
      onActivate?.(item.path);
      return;
    }
    if (
      !hasFolderNameConflict &&
      item.is_directory &&
      item.can_navigate &&
      item.display_mode !== 'internal_assets'
    ) {
      onNavigate?.(item.folder_name);
    }
  };

  return (
    <ContextMenu
      content={
        isBulkSelection ? (
          <BulkContextMenu {...bulkMenuProps} />
        ) : (
          <FolderCardContextMenu
            folder={actionItem}
            onRename={() => !mutationsDisabled && onRename?.(item)}
            onDelete={() => !mutationsDisabled && onDelete?.(item)}
            onToggle={() => !switchDisabled && onToggleEnabled?.(item)}
            onToggleFavorite={() => !mutationsDisabled && onToggleFavorite?.(item)}
            onEnableOnlyThis={
              onEnableOnlyThis && !switchDisabled ? () => onEnableOnlyThis(item) : undefined
            }
            onOpenMoveDialog={mutationsDisabled ? undefined : onOpenMoveDialog}
            onNavigate={hasFolderNameConflict ? undefined : onNavigate}
            onToggleSafe={mutationsDisabled ? undefined : () => onToggleSafe?.(item)}
            onSyncWithDb={onSyncWithDb && !mutationsDisabled ? () => onSyncWithDb(item) : undefined}
            onInspectConflicts={
              hasConflict && !hasFolderNameConflict && onInspectConflicts
                ? () => onInspectConflicts(item)
                : undefined
            }
            hasFolderNameConflict={hasFolderNameConflict}
            mutationsDisabled={mutationsDisabled}
          />
        )
      }
    >
      <div
        id={`grid-item-${item.path}`}
        data-folder-drop-path={canAcceptCoverDrop ? item.path : undefined}
        onClick={handleClick}
        onDoubleClick={handleDoubleClick}
        onContextMenu={handleContextClick}
        tabIndex={isConflictGroup ? 0 : undefined}
        role={isConflictGroup ? 'gridcell' : undefined}
        aria-label={
          isConflictGroup ? t('card.conflict_group_label', { name: item.display_name }) : undefined
        }
        onKeyDown={(event) => {
          if (isConflictGroup && (event.key === 'Enter' || event.key === ' ')) {
            event.preventDefault();
            event.stopPropagation();
            onActivate?.(item.path);
          }
        }}
        className={`
        group flex h-full items-center gap-3 rounded-md border p-2 cursor-pointer transition-[background-color,border-color] duration-150
        ${item.display_mode === 'internal_assets' ? 'opacity-50' : ''}
        ${!isConflictGroup && !item.is_effectively_active ? 'opacity-[0.65] grayscale-[0.8]' : ''}
        ${
          isActive
            ? 'border-primary/60 bg-primary/10'
            : isSelected
              ? 'border-primary/50 bg-primary/10'
              : 'border-base-content/5 bg-base-200 hover:bg-base-300'
        }
      `}
      >
        <div className="group relative w-10 h-10 shrink-0 bg-base-300 rounded-md overflow-hidden flex items-center justify-center select-none border border-base-content/5">
          {thumbLoading ? (
            <div className="w-full h-full skeleton bg-base-300" />
          ) : thumbnailSrc ? (
            <img
              src={isHiddenByMask && censorVariantUrl ? censorVariantUrl : thumbnailSrc}
              alt=""
              decoding="async"
              className={`w-full h-full object-cover opacity-90 ${
                isHiddenByMask && !censorVariantUrl ? 'blur-md' : ''
              }`}
              style={buildThumbnailCropStyle(item.thumbnail_crop)}
              draggable={false}
              onError={() => setImgError(true)}
            />
          ) : item.is_directory ? (
            <Folder
              size={18}
              className={`text-base-content/20 ${isHiddenByMask ? 'blur-sm' : ''}`}
            />
          ) : (
            <File size={18} className={`text-base-content/20 ${isHiddenByMask ? 'blur-sm' : ''}`} />
          )}

          {/* Bulk selection stays centered over the thumbnail in the compact row layout. */}
          {!isConflictGroup && (
            <div
              className={`pointer-events-none absolute inset-0 z-20 flex items-center justify-center transition-opacity duration-150
              ${isSelected ? 'opacity-100' : 'opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100'}`}
            >
              <input
                type="checkbox"
                className="pointer-events-auto checkbox checkbox-primary checkbox-xs border shadow-sm bg-base-100"
                checked={isSelected}
                onChange={(e) => {
                  e.stopPropagation();
                  const isShift =
                    e.nativeEvent instanceof MouseEvent && (e.nativeEvent as MouseEvent).shiftKey;
                  toggleSelection(item.path, true, isShift);
                }}
                onClick={(e) => e.stopPropagation()}
              />
            </div>
          )}
        </div>

        <div className="min-w-0 flex-1 flex items-center gap-3">
          <div
            className={`text-sm font-medium truncate leading-tight flex-1
            ${isActive || isSelected ? 'text-primary' : 'text-base-content/80'}
            ${!isConflictGroup && !displayedSwitchPolicy.checked ? 'line-through text-base-content/50' : ''}
            ${!item.is_effectively_active && displayedSwitchPolicy.checked ? 'text-base-content/55' : ''}`}
          >
            {item.display_name}
          </div>

          {/* Node type badge */}
          {typeChip && (
            <div
              className={`flex items-center gap-0.5 rounded-md px-1.5 py-0.5 shrink-0 ${typeChip.className}`}
            >
              <typeChip.icon size={10} />
              <span className="text-[11px] font-medium">{typeChip.label}</span>
            </div>
          )}

          {item.target_skin && (
            <span className="badge badge-xs badge-ghost shrink-0 max-w-28 truncate">
              {item.target_skin}
            </span>
          )}

          {(hasFolderNameConflict || hasConflict || hasUpdate) && (
            <div className="flex shrink-0 items-center rounded-md border border-base-content/10 bg-base-100 p-0.5">
              {hasUpdate && (
                <div
                  role="img"
                  aria-label={t('card.update_available')}
                  className="flex h-5 w-5 items-center justify-center rounded-sm text-primary"
                  title={t('card.update_available_title')}
                >
                  <ArrowUpCircle size={11} />
                </div>
              )}
              {hasUpdate && (hasFolderNameConflict || hasConflict) && (
                <span className="h-3 w-px bg-base-content/15" />
              )}
              {hasFolderNameConflict && (
                <div
                  role="img"
                  aria-label={t('card.name_conflict')}
                  className="flex h-5 w-5 items-center justify-center rounded-sm text-warning"
                  title={t('card.name_conflict_title')}
                >
                  <AlertTriangle size={10} />
                </div>
              )}
              {hasFolderNameConflict && hasConflict && (
                <span className="h-3 w-px bg-base-content/15" />
              )}
              {hasConflict && (
                <div
                  role="img"
                  aria-label={t('card.shared_hash')}
                  className="flex h-5 w-5 items-center justify-center rounded-sm text-info"
                  title={t('card.hash_conflict_title')}
                >
                  <Copy size={10} />
                </div>
              )}
            </div>
          )}

          {/* Corrupt badge */}
          {!hasConflict && !hasFolderNameConflict && item.warnings.length > 0 && (
            <div
              className="flex items-center gap-0.5 px-1.5 py-0.5 bg-error/20 text-error rounded-md shrink-0"
              title={primaryWarningText || item.warnings.join('\n') || t('card.corrupt_ini_title')}
            >
              <AlertTriangle size={10} />
              <span className="text-[11px] font-medium">{t('badges.corrupt')}</span>
            </div>
          )}

          {isConflictGroup ? (
            <span className="shrink-0 text-xs font-medium text-warning">
              {t('card.open_conflict')}
            </span>
          ) : (
            <div className="flex items-center gap-2 shrink-0">
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  if (mutationsDisabled) {
                    return;
                  }
                  onToggleFavorite?.(item);
                }}
                className={`rounded-full p-1 transition-[color,opacity] duration-150
                 ${
                   item.is_favorite
                     ? 'text-warning opacity-100'
                     : 'text-base-content/45 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100 hover:text-warning'
                 }
               `}
                title={t(item.is_favorite ? 'card.unfavorite' : 'card.favorite')}
                disabled={mutationsDisabled}
              >
                <Star
                  size={16}
                  className={`drop-shadow-sm ${item.is_favorite ? 'fill-current' : ''}`}
                />
              </button>
              <label
                className="flex items-center gap-1.5 cursor-pointer"
                onClick={(e) => e.stopPropagation()}
              >
                <WorkspaceSwitchControl
                  node={item}
                  policy={displayedSwitchPolicy}
                  isPending={switchDisabled}
                  isBusy={isSwitchBusy}
                  size="xs"
                  ariaLabel={t('common:actions.toggle')}
                  onToggle={() => {
                    if (!switchDisabled) {
                      onToggleEnabled?.(item);
                    }
                  }}
                />
                <WorkspaceSwitchLabel
                  node={actionItem}
                  policy={displayedSwitchPolicy}
                  className="hidden text-xs text-base-content/60 sm:inline"
                />
                {inactiveReasonText && !displayedSwitchPolicy.checked && (
                  <span className="hidden text-xs text-warning sm:inline">
                    {inactiveReasonText}
                  </span>
                )}
              </label>
            </div>
          )}
        </div>
      </div>
    </ContextMenu>
  );
}

/** Memoized FolderListRow — prevents re-renders when virtualizer recalculates but props are unchanged */
const FolderListRow = memo(
  FolderListRowInner,
  (prev, next) =>
    prev.item === next.item &&
    prev.isSelected === next.isSelected &&
    prev.isActive === next.isActive &&
    prev.selectionSize === next.selectionSize &&
    prev.hasConflict === next.hasConflict &&
    prev.hasFolderNameConflict === next.hasFolderNameConflict &&
    prev.hasUpdate === next.hasUpdate &&
    prev.isLockedByParent === next.isLockedByParent &&
    prev.pendingDesiredEnabled === next.pendingDesiredEnabled &&
    prev.isSwitchBusy === next.isSwitchBusy &&
    prev.mutationsDisabled === next.mutationsDisabled &&
    prev.switchDisabled === next.switchDisabled,
);
export default FolderListRow;
