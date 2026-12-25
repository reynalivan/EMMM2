import { ImagePlus, Star } from 'lucide-react';
import { stripTypedDisabledPrefix } from '../../../shared/lib/disabledPrefix';
import { useState, memo, useCallback, type ReactNode } from 'react';
import { ContextMenu } from '../../../shared/ui/components/ui/ContextMenu';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { buildThumbnailCropStyle } from '@/shared/lib/thumbnailCrop';
import FolderCardContextMenu from './FolderCardContextMenu';
import BulkContextMenu from './BulkContextMenu';
import { WorkspaceSwitchControl, WorkspaceSwitchLabel } from '@/features/workspace-runtime';
import { useFolderNodeView } from '../hooks/useFolderNodeView';
import { useFolderCardCoverDrop } from '../hooks/useFolderCardCoverDrop';
import { FolderCardStatusIcons } from './FolderCardStatusIcons';
import FolderCardThumbnail from './FolderCardThumbnail';

interface FolderCardProps {
  folder: WorkspaceExplorerNode;
  isSelected: boolean;
  isActive?: boolean;
  onNavigate: (name: string) => void;
  toggleSelection: (id: string, multi: boolean, isShift?: boolean) => void;
  onActivate?: (path: string) => void;
  onToggleEnabled?: (folder: WorkspaceExplorerNode) => void;
  onToggleFavorite?: (folder: ModFolder) => void;
  onRename?: (folder: ModFolder) => void;
  onDelete?: (folder: ModFolder) => void;
  onEnableOnlyThis?: (folder: ModFolder) => void;
  isRenaming?: boolean;
  onRenameSubmit?: (newName: string) => void;
  onRenameCancel?: () => void;
  isFocused?: boolean;
  selectionSize?: number;
  onBulkToggle?: (enable: boolean) => void;
  onBulkDelete?: () => void;
  onBulkTag?: () => void;
  onBulkFavorite?: (favorite: boolean) => void;
  onBulkSafe?: (safe: boolean) => void;
  onBulkPin?: (pin: boolean) => void;
  onBulkMoveToObject?: () => void;
  onOpenMoveDialog?: (folder: ModFolder) => void;
  onToggleSafe?: (folder: ModFolder) => void;
  onSyncWithDb?: (folder: ModFolder) => void;
  onInspectConflicts?: (folder: WorkspaceExplorerNode) => void;
  hasConflict?: boolean;
  hasFolderNameConflict?: boolean;
  hasUpdate?: boolean;
  /** True when an ancestor folder in the current path has DISABLED prefix */
  isLockedByParent?: boolean;
  /** The immediate desired state while a switch transaction is in flight. */
  pendingDesiredEnabled?: boolean;
  /** A switch for this folder is in flight; used for accessible busy state only. */
  isSwitchBusy?: boolean;
  mutationsDisabled?: boolean;
  switchDisabled?: boolean;
  compact?: boolean;
  isImageDropTarget?: boolean;
  onDropImageUrl?: (folderPath: string, objectName: string, imageUrl: string) => void;
  mediaOverlay?: ReactNode;
}

function FolderCardInner({
  folder,
  isSelected,
  isActive,
  onNavigate,
  toggleSelection,
  onActivate,
  onToggleEnabled,
  onToggleFavorite,
  onRename,
  onDelete,
  onEnableOnlyThis,
  isRenaming = false,
  onRenameSubmit,
  onRenameCancel,
  isFocused = false,
  selectionSize = 0,
  onBulkToggle,
  onBulkDelete,
  onBulkTag,
  onBulkFavorite,
  onBulkSafe,
  onBulkPin,
  onBulkMoveToObject,
  onOpenMoveDialog,
  onToggleSafe,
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
  compact = false,
  isImageDropTarget = false,
  onDropImageUrl,
  mediaOverlay,
}: FolderCardProps) {
  const {
    t,
    typeChip,
    actionNode: actionFolder,
    primaryWarningText,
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
  } = useFolderNodeView({
    node: folder,
    variant: 'card',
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
  const cardSwitchPolicy = isLockedByParent
    ? { ...displayedSwitchPolicy, label: t('common:status.disabled') }
    : displayedSwitchPolicy;
  const [renameValue, setRenameValue] = useState(folder.name);

  const handleToggleClick = useCallback(
    (e?: React.MouseEvent | React.ChangeEvent) => {
      e?.stopPropagation();
      if (switchDisabled) {
        return;
      }

      onToggleEnabled?.(folder);
    },
    [folder, switchDisabled, onToggleEnabled],
  );

  // Sync rename value when folder changes or rename starts
  if (!isRenaming && renameValue !== folder.name) {
    setRenameValue(folder.name);
  }

  const handleRenameKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter') {
      e.stopPropagation();
      const finalVal = renameValue.trim();
      if (finalVal) onRenameSubmit?.(finalVal);
      else onRenameCancel?.();
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      onRenameCancel?.();
    }
  };

  const handleDoubleClick = () => {
    if (hasFolderNameConflict && folder.conflict_group_id) {
      onActivate?.(folder.path);
      return;
    }
    if (!hasFolderNameConflict && folder.is_directory && folder.can_navigate) {
      onNavigate(folder.folder_name);
    }
  };

  const hasNamingConflict = hasFolderNameConflict || !!folder.conflict_state;
  const isConflictGroup = Boolean(hasFolderNameConflict && folder.conflict_group_id);
  const {
    canAcceptCoverDrop,
    showCoverDropHighlight,
    handleCardDragOver,
    handleCardDragLeave,
    handleCardDrop,
  } = useFolderCardCoverDrop({
    folderPath: folder.path,
    folderName: folder.name,
    mutationsDisabled,
    isConflictGroup,
    isImageDropTarget,
    onDropImageUrl,
  });

  const renderTitle = (className: string) => (
    <h3 className={className} title={folder.name}>
      {isRenaming ? (
        <input
          autoFocus
          type="text"
          className="input input-xs input-bordered h-6 w-full px-1 text-sm"
          value={renameValue}
          onChange={(e) => setRenameValue(stripTypedDisabledPrefix(e.target.value))}
          onKeyDown={handleRenameKeyDown}
          onClick={(e) => e.stopPropagation()}
          onBlur={() => onRenameCancel?.()}
        />
      ) : (
        folder.name
      )}
    </h3>
  );

  const renderSwitchAndIcons = (isCompact: boolean) => {
    const labelTone = isCompact
      ? cardSwitchPolicy.checked
        ? 'text-base-content/80'
        : 'text-base-content/50'
      : cardSwitchPolicy.checked
        ? 'text-white/75'
        : 'text-white/45';

    return (
      <div className="relative z-10 flex items-center justify-between gap-2">
        {isConflictGroup ? (
          <span
            className={`flex ${isCompact ? 'min-h-7' : 'min-h-8'} items-center text-xs font-medium text-warning`}
          >
            {t('card.open_conflict')}
          </span>
        ) : (
          <label
            className={`flex ${isCompact ? 'min-h-7' : 'min-h-8'} cursor-pointer items-center gap-2`}
            onClick={(e) => e.stopPropagation()}
          >
            <WorkspaceSwitchControl
              node={folder}
              policy={cardSwitchPolicy}
              isPending={switchDisabled}
              isBusy={isSwitchBusy}
              size="sm"
              ariaLabel={t('common:actions.toggle')}
              onToggle={() => {
                handleToggleClick();
              }}
            />
            <WorkspaceSwitchLabel
              node={actionFolder}
              policy={cardSwitchPolicy}
              className={`text-xs font-medium leading-none ${labelTone}`}
            />
          </label>
        )}
        <FolderCardStatusIcons
          isCompact={isCompact}
          isLockedByParent={isLockedByParent}
          hasUpdate={hasUpdate}
          hasNamingConflict={hasNamingConflict}
          hasConflict={hasConflict}
          isMisplaced={folder.is_misplaced}
          warnings={folder.warnings}
          primaryWarningText={primaryWarningText}
          typeChip={typeChip}
          canNavigate={folder.can_navigate}
          isConflictGroup={isConflictGroup}
        />
      </div>
    );
  };

  return (
    <ContextMenu
      content={
        isBulkSelection ? (
          <BulkContextMenu {...bulkMenuProps} />
        ) : (
          <FolderCardContextMenu
            folder={actionFolder}
            onRename={() => !mutationsDisabled && onRename?.(folder)}
            onDelete={() => !mutationsDisabled && onDelete?.(folder)}
            onToggle={() => {
              if (!switchDisabled) {
                handleToggleClick();
              }
            }}
            onToggleFavorite={() => !mutationsDisabled && onToggleFavorite?.(folder)}
            onEnableOnlyThis={
              onEnableOnlyThis && !switchDisabled ? () => onEnableOnlyThis(folder) : undefined
            }
            onOpenMoveDialog={mutationsDisabled ? undefined : onOpenMoveDialog}
            onNavigate={hasFolderNameConflict ? undefined : onNavigate}
            hasFolderNameConflict={hasFolderNameConflict}
            mutationsDisabled={mutationsDisabled}
            onToggleSafe={mutationsDisabled ? undefined : () => onToggleSafe?.(folder)}
            onSyncWithDb={
              onSyncWithDb && !mutationsDisabled ? () => onSyncWithDb(folder) : undefined
            }
            onInspectConflicts={
              hasConflict && !hasFolderNameConflict && onInspectConflicts
                ? () => onInspectConflicts(folder)
                : undefined
            }
          />
        )
      }
    >
      <div
        id={`grid-item-${folder.path}`}
        data-folder-drop-path={canAcceptCoverDrop ? folder.path : undefined}
        data-drop-target={showCoverDropHighlight ? 'true' : undefined}
        onClick={handleClick}
        onDoubleClick={handleDoubleClick}
        onDragOver={handleCardDragOver}
        onDragLeave={handleCardDragLeave}
        onDrop={handleCardDrop}
        onKeyDown={(event) => {
          if (isConflictGroup && (event.key === 'Enter' || event.key === ' ')) {
            event.preventDefault();
            event.stopPropagation();
            onActivate?.(folder.path);
          }
        }}
        className={`
          group relative flex h-full w-full cursor-pointer flex-col border border-transparent
          transition-[background-color,border-color,box-shadow] duration-150 motion-reduce:transition-none
          hover:z-50 focus-within:z-50
          ${compact ? 'overflow-hidden' : ''}
          ${isSelected ? 'rounded-none' : 'rounded-xl'}
          ${isSelected ? 'before:pointer-events-none before:absolute before:inset-x-0 before:top-0 before:z-30 before:h-0.5 before:bg-primary' : ''}
          ${isActive || hasNamingConflict ? 'after:pointer-events-none after:absolute after:inset-x-1 after:bottom-0 after:z-20 after:h-0.5' : ''}
          ${hasNamingConflict ? 'after:bg-warning/90' : isActive ? 'after:bg-primary/70' : ''}
          ${
            showCoverDropHighlight
              ? 'ring-2 ring-primary ring-offset-2 ring-offset-base-100'
              : isFocused
                ? 'ring-2 ring-primary'
                : ''
          }
          ${
            isSelected
              ? 'border-primary/65 bg-primary/10 hover:shadow-md hover:shadow-black/20'
              : isActive
                ? 'bg-primary/5 hover:bg-primary/10 hover:shadow-md hover:shadow-black/20'
                : 'bg-base-200 hover:border-base-content/10 hover:bg-base-300 hover:shadow-md hover:shadow-black/20'
          }
        `}
        role="gridcell"
        aria-label={
          isConflictGroup
            ? t('card.conflict_group_label', { name: folder.name })
            : t(cardSwitchPolicy.checked ? 'card.aria_label_enabled' : 'card.aria_label_disabled', {
                name: folder.name,
              })
        }
        tabIndex={0}
      >
        {showCoverDropHighlight && (
          <div className="pointer-events-none absolute inset-0 z-40 flex flex-col items-center justify-center gap-1 rounded-xl bg-primary/20 backdrop-blur-[2px]">
            <ImagePlus size={22} className="text-primary" aria-hidden="true" />
            <span className="rounded bg-base-100/90 px-2 py-0.5 text-[11px] font-medium text-base-content shadow-sm">
              {t('card.drop_cover_hint')}
            </span>
          </div>
        )}

        {compact ? (
          <>
            {thumbnailSrc && (
              <img
                src={isHiddenByMask && censorVariantUrl ? censorVariantUrl : thumbnailSrc}
                alt=""
                decoding="async"
                draggable={false}
                className={`pointer-events-none absolute inset-0 h-full w-full object-cover transition-[opacity,filter] duration-150 motion-reduce:transition-none ${
                  imgLoaded
                    ? 'opacity-30 blur-[2px] group-hover:opacity-45 group-hover:blur-0'
                    : 'opacity-0'
                } ${isHiddenByMask && !censorVariantUrl ? 'blur-xl' : ''}`}
                style={buildThumbnailCropStyle(folder.thumbnail_crop)}
                onError={() => setImgError(true)}
                onLoad={() => setImgLoaded(true)}
              />
            )}
            <div className="pointer-events-none absolute inset-0 bg-gradient-to-b from-base-300/75 via-base-300/65 to-base-300/90" />
            <div className="relative z-10 flex h-full flex-col justify-between p-2.5">
              <div className="flex items-start justify-between gap-1.5">
                {renderTitle(
                  `line-clamp-2 min-w-0 flex-1 select-none text-sm font-medium leading-4 ${isActive ? 'text-primary' : 'text-base-content'}`,
                )}
                {!isConflictGroup && (
                  <div className="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      onClick={(event) => {
                        event.stopPropagation();
                        if (!mutationsDisabled) {
                          onToggleFavorite?.(folder);
                        }
                      }}
                      className={`rounded-full p-0.5 transition-opacity duration-150 ${
                        folder.is_favorite
                          ? 'text-warning opacity-100'
                          : 'text-base-content/50 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100 hover:text-warning'
                      }`}
                      title={t(folder.is_favorite ? 'card.unfavorite' : 'card.favorite')}
                      disabled={mutationsDisabled}
                    >
                      <Star size={14} className={folder.is_favorite ? 'fill-current' : ''} />
                    </button>
                    <input
                      type="checkbox"
                      className={`checkbox checkbox-xs checkbox-primary border-2 bg-base-100 ${
                        isSelected
                          ? 'opacity-100'
                          : 'opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100'
                      }`}
                      checked={isSelected}
                      onChange={(event) => {
                        event.stopPropagation();
                        const isShift =
                          event.nativeEvent instanceof MouseEvent && event.nativeEvent.shiftKey;
                        toggleSelection(folder.path, true, isShift);
                      }}
                      onClick={(event) => event.stopPropagation()}
                    />
                  </div>
                )}
              </div>

              {renderSwitchAndIcons(true)}
            </div>
          </>
        ) : (
          <>
            <FolderCardThumbnail
              folder={folder}
              thumbnailSrc={thumbnailSrc}
              thumbLoading={thumbLoading}
              imgLoaded={imgLoaded}
              imgError={imgError}
              isActive={isActive}
              isSelected={isSelected}
              isHiddenByMask={isHiddenByMask}
              censorVariantUrl={censorVariantUrl}
              mediaOverlay={mediaOverlay}
              isLockedByParent={isLockedByParent}
              hasConflict={hasConflict}
              hasNamingConflict={hasNamingConflict}
              hasUpdate={hasUpdate}
              primaryWarningText={primaryWarningText}
              mutationsDisabled={mutationsDisabled}
              onImageError={() => setImgError(true)}
              onImageLoaded={() => setImgLoaded(true)}
              onToggleFavorite={() => {
                if (!mutationsDisabled) {
                  onToggleFavorite?.(folder);
                }
              }}
              onToggleSelection={(isShift) => toggleSelection(folder.path, true, isShift)}
            />

            {/* Info area */}
            <div
              className={`relative isolate flex h-[92px] flex-none flex-col gap-1 px-3 py-2 bg-base-300/90 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
            >
              <div
                className={`pointer-events-none absolute inset-x-0 -top-8 bottom-0 bg-gradient-to-b from-black/10 via-black/65 to-black/90 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
              />
              {isActive && (
                <div
                  className={`pointer-events-none absolute inset-0 bg-primary/10 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
                />
              )}
              {renderTitle(
                `relative z-10 line-clamp-2 min-h-10 select-none text-sm font-medium leading-5 drop-shadow-sm ${isActive ? 'text-primary' : 'text-white'}`,
              )}
              {folder.target_skin && (
                <span className="relative z-10 badge badge-xs badge-ghost w-fit max-w-full truncate opacity-90">
                  {folder.target_skin}
                </span>
              )}

              {renderSwitchAndIcons(false)}
            </div>
          </>
        )}
      </div>
    </ContextMenu>
  );
}

/** Memoized FolderCard — ignores volatile callback identities when visual props are unchanged. */
const FolderCard = memo(
  FolderCardInner,
  (prev, next) =>
    prev.folder === next.folder &&
    prev.isSelected === next.isSelected &&
    prev.isActive === next.isActive &&
    prev.isRenaming === next.isRenaming &&
    prev.isFocused === next.isFocused &&
    prev.selectionSize === next.selectionSize &&
    prev.hasConflict === next.hasConflict &&
    prev.hasFolderNameConflict === next.hasFolderNameConflict &&
    prev.hasUpdate === next.hasUpdate &&
    prev.isLockedByParent === next.isLockedByParent &&
    prev.pendingDesiredEnabled === next.pendingDesiredEnabled &&
    prev.isSwitchBusy === next.isSwitchBusy &&
    prev.mutationsDisabled === next.mutationsDisabled &&
    prev.switchDisabled === next.switchDisabled &&
    prev.compact === next.compact &&
    prev.isImageDropTarget === next.isImageDropTarget &&
    prev.mediaOverlay === next.mediaOverlay,
);
export default FolderCard;
