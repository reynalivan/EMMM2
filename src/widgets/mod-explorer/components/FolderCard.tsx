import { Folder } from 'lucide-react';
import { stripTypedDisabledPrefix } from '../../../shared/lib/disabledPrefix';
import { useState, memo, useCallback } from 'react';
import { ContextMenu } from '../../../shared/ui/components/ui/ContextMenu';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import FolderCardContextMenu from './FolderCardContextMenu';
import BulkContextMenu from './BulkContextMenu';
import { WorkspaceSwitchControl } from '@/features/workspace-runtime';
import { WorkspaceSwitchLabel } from '@/features/workspace-runtime';
import { useFolderNodeView } from '../hooks/useFolderNodeView';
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
  hasConflict?: boolean;
  hasFolderNameConflict?: boolean;
  /** True when an ancestor folder in the current path has DISABLED prefix */
  isLockedByParent?: boolean;
  /** The immediate desired state while a switch transaction is in flight. */
  pendingDesiredEnabled?: boolean;
  /** A switch for this folder is in flight; used for accessible busy state only. */
  isSwitchBusy?: boolean;
  mutationsDisabled?: boolean;
  switchDisabled?: boolean;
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
  hasConflict = false,
  hasFolderNameConflict = false,
  isLockedByParent = false,
  pendingDesiredEnabled,
  isSwitchBusy = false,
  mutationsDisabled = false,
  switchDisabled = mutationsDisabled,
}: FolderCardProps) {
  const {
    t,
    typeChip,
    actionNode: actionFolder,
    primaryWarningText,
    switchPolicy,
    thumbnailSrc,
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
  const displayedSwitchPolicy =
    pendingDesiredEnabled === undefined
      ? switchPolicy
      : {
          ...switchPolicy,
          checked: pendingDesiredEnabled,
          label: switchPolicy.blocked
            ? switchPolicy.label
            : t(pendingDesiredEnabled ? 'common:status.enabled' : 'common:status.disabled'),
        };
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
            onToggleSafe={mutationsDisabled ? undefined : () => onToggleSafe?.(folder)}
            onSyncWithDb={
              onSyncWithDb && !mutationsDisabled ? () => onSyncWithDb(folder) : undefined
            }
          />
        )
      }
    >
      <div
        id={`grid-item-${folder.path}`}
        onClick={handleClick}
        onDoubleClick={handleDoubleClick}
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
          ${isSelected ? 'rounded-none' : 'rounded-xl'}
          ${isSelected ? 'before:pointer-events-none before:absolute before:inset-x-0 before:top-0 before:z-30 before:h-0.5 before:bg-primary' : ''}
          ${isActive || hasNamingConflict ? 'after:pointer-events-none after:absolute after:inset-x-1 after:bottom-0 after:z-20 after:h-0.5' : ''}
          ${hasNamingConflict ? 'after:bg-warning/90' : isActive ? 'after:bg-primary/70' : ''}
          ${
            isSelected
              ? 'border-primary/65 bg-primary/10 hover:shadow-md hover:shadow-black/20'
              : isActive
                ? 'bg-primary/5 hover:bg-primary/10 hover:shadow-md hover:shadow-black/20'
                : 'bg-base-200 hover:border-base-content/10 hover:bg-base-300 hover:shadow-md hover:shadow-black/20'
          }
          ${isFocused ? 'ring-2 ring-primary' : ''}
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
        <FolderCardThumbnail
          folder={folder}
          thumbnailSrc={thumbnailSrc}
          thumbLoading={thumbLoading}
          imgLoaded={imgLoaded}
          imgError={imgError}
          isActive={isActive}
          isSelected={isSelected}
          isHiddenByMask={false}
          isLockedByParent={isLockedByParent}
          hasConflict={hasConflict}
          hasNamingConflict={hasNamingConflict}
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
          className={`relative isolate flex h-[92px] flex-none flex-col gap-1 px-3 py-2 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
        >
          {thumbnailSrc && (
            <div
              className={`pointer-events-none absolute inset-x-0 -top-8 bottom-0 overflow-hidden ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
            >
              <img
                src={thumbnailSrc}
                alt=""
                aria-hidden="true"
                loading="lazy"
                decoding="async"
                className="absolute inset-0 h-full w-full scale-110 object-cover opacity-100 blur-2xl brightness-75"
              />
            </div>
          )}
          <div
            className={`pointer-events-none absolute inset-x-0 -top-8 bottom-0 bg-gradient-to-b from-black/10 via-black/65 to-black/90 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
          />
          {isActive && (
            <div
              className={`pointer-events-none absolute inset-0 bg-primary/10 ${isSelected ? 'rounded-none' : 'rounded-b-xl'}`}
            />
          )}
          <h3
            className={`relative z-10 line-clamp-2 min-h-10 select-none text-sm font-medium leading-5 drop-shadow-sm ${isActive ? 'text-primary' : 'text-white'}`}
            title={folder.name}
          >
            {isRenaming ? (
              <input
                autoFocus
                type="text"
                className="input input-xs input-bordered w-full h-6 px-1 text-sm"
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

          <div className="relative z-10 flex items-center justify-between gap-2">
            {isConflictGroup ? (
              <span className="flex min-h-8 items-center text-xs font-medium text-warning">
                {t('card.open_conflict')}
              </span>
            ) : (
              <label
                className="flex min-h-8 cursor-pointer items-center gap-2"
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
                <div className="flex flex-col">
                  <WorkspaceSwitchLabel
                    node={actionFolder}
                    policy={cardSwitchPolicy}
                    className={`text-xs font-medium leading-none ${cardSwitchPolicy.checked ? 'text-white/75' : 'text-white/45'}`}
                  />
                </div>
              </label>
            )}
            <div className="relative z-10 flex items-center gap-1">
              {!isLockedByParent && typeChip && (
                <span
                  role="img"
                  aria-label={typeChip.label}
                  className="tooltip tooltip-top relative z-50 flex h-8 w-8 items-center justify-center text-white/75"
                  data-tip={typeChip.label}
                >
                  <typeChip.icon size={14} aria-hidden="true" />
                </span>
              )}
              {folder.can_navigate && !isConflictGroup && (
                <span
                  className="tooltip tooltip-top relative z-50 flex h-8 w-8 items-center justify-center text-white/70"
                  data-tip={t('card.directory_navigate_hint')}
                >
                  <span aria-hidden="true">
                    <Folder size={16} aria-hidden="true" />
                  </span>
                </span>
              )}
            </div>
          </div>
        </div>
      </div>
    </ContextMenu>
  );
}

/** Memoized FolderCard — prevents re-renders when virtualizer recalculates but props are unchanged */
const FolderCard = memo(FolderCardInner);
export default FolderCard;
