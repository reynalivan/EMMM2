import { memo, type Ref, useMemo, useState } from 'react';
import {
  Component,
  Flame,
  Droplets,
  Zap,
  Wind,
  Snowflake,
  Leaf,
  Mountain,
  Star,
  Sword,
  Users,
  Pin,
  PowerOff,
  AlertTriangle,
  ArrowUpCircle,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import type { WorkspaceObjectNode } from '@/entities/workspace';
import { cn, getFileUrl } from '../../../shared/lib/utils';
import { useThumbnail } from '@/entities/mod';
import { useSettings } from '@/entities/settings';
import { buildWorkspaceSwitchPolicy } from '@/features/workspace-runtime';
import { WorkspaceSwitchLabel } from '@/features/workspace-runtime';

/** Element icon map for metadata display */
const ELEMENT_ICONS: Record<string, typeof Flame> = {
  Pyro: Flame,
  Hydro: Droplets,
  Electro: Zap,
  Anemo: Wind,
  Cryo: Snowflake,
  Dendro: Leaf,
  Geo: Mountain,
};

interface ParsedMeta {
  element?: string;
  weapon_type?: string;
  rarity?: number;
  gender?: string;
  path?: string;
}

function parseMetadata(raw: string | undefined): ParsedMeta {
  if (!raw) return {};
  try {
    return JSON.parse(raw) as ParsedMeta;
  } catch {
    return {};
  }
}

interface ObjectRowItemProps extends React.HTMLAttributes<HTMLDivElement> {
  obj: WorkspaceObjectNode;
  isSelected: boolean;
  isMobile: boolean;
  onClick: () => void;
  ref?: Ref<HTMLDivElement>;
  /** When true, show a "Move to {name}" overlay for DnD */
  isDropTarget?: boolean;
  /** Bulk-select state */
  isBulkSelected?: boolean;
  onToggleBulkSelect?: (id: string, ctrl: boolean, shift: boolean) => void;
  /** An enable/disable switch for this object is waiting on the backend. */
  isSwitchPending?: boolean;
  pendingDesiredEnabled?: boolean;
  hasHashConflict?: boolean;
  activeGameId?: string;
  activeGameModPath?: string;
}

function ObjectRowItemInner({
  obj,
  isSelected,
  isMobile,
  onClick,
  ref,
  className,
  isDropTarget,
  isBulkSelected = false,
  onToggleBulkSelect,
  isSwitchPending = false,
  pendingDesiredEnabled,
  hasHashConflict = false,
  activeGameId,
  activeGameModPath,
  ...rest
}: ObjectRowItemProps) {
  const { t } = useTranslation(['objects', 'common']);
  const { settings } = useSettings();
  const isSafeModeActive = Boolean(
    activeGameId && settings?.safety?.runtime_safe_mode_by_game?.[activeGameId],
  );
  const maskThumbnail =
    isSafeModeActive && (obj.unsafe_mod_count > 0 || obj.unclassified_mod_count > 0);

  // Dynamic thumbnail: resolve from physical folder (same as FolderGrid)
  const absFolderPath =
    activeGameModPath && obj.folder_path ? `${activeGameModPath}/${obj.folder_path}` : null;
  const {
    data: dynamicThumb,
    isFetched: dynamicThumbFetched,
    dataUpdatedAt: dynamicThumbUpdatedAt = 0,
  } = useThumbnail(activeGameId || '', absFolderPath ?? '', !!absFolderPath);

  // Hold DB fallback until dynamic scan settles so rows don't double-load/flicker.
  const thumbnailUrl = dynamicThumb
    ? dynamicThumb
    : (!absFolderPath || dynamicThumbFetched !== false) && obj.thumbnail_path
      ? getFileUrl(obj.thumbnail_path)
      : null;

  const [imgError, setImgError] = useState(false);

  // Reset imgError when thumbnailUrl or query refresh timestamp changes.
  const thumbStateKey = `${thumbnailUrl ?? ''}:${dynamicThumbUpdatedAt}`;
  const [prevThumbStateKey, setPrevThumbStateKey] = useState(thumbStateKey);
  if (thumbStateKey !== prevThumbStateKey) {
    setPrevThumbStateKey(thumbStateKey);
    if (imgError) setImgError(false);
  }

  const meta = useMemo(() => parseMetadata(obj.metadata), [obj.metadata]);
  const switchPolicy = useMemo(() => buildWorkspaceSwitchPolicy(t, obj), [obj, t]);
  const displayedSwitchPolicy =
    pendingDesiredEnabled === undefined
      ? switchPolicy
      : {
          ...switchPolicy,
          checked: pendingDesiredEnabled,
          label: t(pendingDesiredEnabled ? 'common:status.enabled' : 'common:status.disabled'),
        };

  const ElementIcon = meta.element ? ELEMENT_ICONS[meta.element] : null;

  /** Object disabled is driven only by the physical object folder prefix on disk. */
  const isDisabled =
    pendingDesiredEnabled === undefined ? obj.is_object_disabled : !pendingDesiredEnabled;
  const isInactive =
    (pendingDesiredEnabled === undefined ? !obj.is_effectively_active : !pendingDesiredEnabled) &&
    obj.mod_count > 0;
  const hasAnyConflict = obj.has_naming_conflict || hasHashConflict;

  return (
    <div
      ref={ref}
      {...rest}
      data-object-id={obj.id}
      aria-busy={isSwitchPending}
      role="button"
      tabIndex={0}
      className={cn(
        'workspace-interactive group relative flex w-full select-none items-center gap-3 rounded-lg border px-2 py-1.5 outline-none focus-visible:ring-1 focus-visible:ring-primary/50',
        obj.has_naming_conflict ? 'border-warning/50 ring-1 ring-warning/30' : 'border-transparent',
        isSelected
          ? 'bg-primary/10 border-primary/20 shadow-sm'
          : isDropTarget
            ? 'bg-primary/5 border-primary/30 ring-1 ring-primary/40'
            : 'hover:bg-base-200/50 hover:border-base-300/30',
        isInactive && !isSelected && 'bg-base-200/25',
        isMobile ? 'px-3 py-2.5' : 'px-2 py-1',
        className,
      )}
      onClick={onClick}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          onClick();
        }
      }}
    >
      {/* Thumbnail or Checkbox (replaces thumbnail on hover/check) */}
      <div
        className={cn(
          'relative flex shrink-0 items-center justify-center overflow-hidden rounded-xl border border-base-content/5 bg-base-300 transition-[background-color,border-color] duration-150',
          isMobile ? 'w-16 h-16' : 'h-13 w-13',
          isSelected && 'border-primary/20 bg-base-100',
          isBulkSelected && 'bg-primary/20 border-primary',
        )}
      >
        {/* Avatar Layer */}
        <div
          className={cn(
            'absolute inset-0 flex items-center justify-center transition-opacity duration-200',
            isBulkSelected
              ? 'opacity-0'
              : 'opacity-100 group-hover:opacity-0 group-focus-within:opacity-0',
          )}
        >
          {thumbnailUrl && !imgError ? (
            <img
              src={thumbnailUrl}
              alt={obj.name}
              className={cn(
                'h-full w-full object-cover transition-opacity duration-150 group-hover:opacity-95 group-focus-within:opacity-95',
                isDisabled && 'grayscale brightness-75 opacity-90',
                maskThumbnail && 'blur-md',
              )}
              loading="lazy"
              onError={() => setImgError(true)}
            />
          ) : (
            <Component
              size={isMobile ? 22 : 20}
              className={cn(
                'text-base-content/30 transition-colors',
                isSelected && 'text-primary/60',
                isDisabled && 'grayscale',
              )}
            />
          )}
          {/* Power-off overlay when fully disabled */}
          {isDisabled && (
            <div
              data-testid="power-off-overlay"
              className="absolute inset-0 flex items-center justify-center bg-overlay-mask rounded-xl pointer-events-none"
            >
              <PowerOff size={isMobile ? 18 : 15} className="text-base-content/75 drop-shadow" />
            </div>
          )}
          {/* Naming Conflict overlay (both X and DISABLED X exist) */}
          {obj.has_naming_conflict && (
            <div
              className="absolute inset-0 flex items-center justify-center bg-warning/20 rounded-xl pointer-events-none"
              title={t('item.conflict_tooltip')}
            >
              <AlertTriangle size={isMobile ? 16 : 13} className="text-warning drop-shadow" />
            </div>
          )}
        </div>

        {/* Checkbox Layer */}
        {onToggleBulkSelect && (
          <div
            className={cn(
              'absolute inset-0 flex items-center justify-center transition-opacity duration-200',
              isBulkSelected
                ? 'opacity-100'
                : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100',
            )}
          >
            <input
              type="checkbox"
              className="checkbox checkbox-primary"
              checked={isBulkSelected}
              onChange={(e) => {
                e.stopPropagation();
                const isShift =
                  e.nativeEvent instanceof MouseEvent && (e.nativeEvent as MouseEvent).shiftKey;
                // Always toggle as ctrl-click so checking/unchecking doesn't clear others
                onToggleBulkSelect(obj.id, true, isShift);
              }}
              onClick={(e) => e.stopPropagation()}
            />
          </div>
        )}
      </div>

      <div className="flex-1 min-w-0 flex flex-col gap-0.5">
        {/* Name row */}
        <div className="flex items-center justify-between gap-2">
          <span
            className={cn(
              'font-medium truncate text-sm transition-colors',
              isSelected
                ? 'text-primary'
                : 'text-base-content/90 group-hover:text-base-content group-focus-within:text-base-content',
              isDisabled && 'line-through text-base-content/40',
              isInactive && !isDisabled && 'text-base-content/55',
            )}
          >
            {obj.name}
          </span>

          <div className="flex items-center gap-1.5">
            {obj.is_pinned ? (
              <Pin size={12} className="text-base-content/45 rotate-45" aria-hidden="true" />
            ) : null}
            {obj.available_update_count > 0 ? (
              <span
                data-testid="object-update-indicator"
                className="badge badge-xs gap-0.5 border-0 bg-info/15 font-mono font-medium tabular-nums text-info"
                title={t('item.updates_available', { count: obj.available_update_count })}
              >
                <ArrowUpCircle size={10} aria-hidden="true" />
                {obj.available_update_count}
              </span>
            ) : null}
            {hasAnyConflict ? (
              <span
                className="badge badge-xs gap-1 border-0 bg-error/15 font-mono font-medium tabular-nums text-error"
                title={t(
                  obj.has_naming_conflict ? 'item.conflict_tooltip' : 'item.hash_conflict_tooltip',
                )}
              >
                <AlertTriangle size={10} aria-hidden="true" />
                {`${obj.enabled_count}/${obj.mod_count}`}
              </span>
            ) : obj.mod_count === 0 ? (
              <span className="px-1 font-mono text-xs tabular-nums text-base-content/25">0</span>
            ) : obj.enabled_count > 0 && !isDisabled ? (
              <span className="px-1 font-mono text-xs font-medium tabular-nums text-success">
                {`${obj.enabled_count}/${obj.mod_count}`}
              </span>
            ) : (
              <span className="badge badge-xs border-0 bg-base-300/35 font-mono tabular-nums text-base-content/45">
                {`${obj.enabled_count}/${obj.mod_count}`}
              </span>
            )}
          </div>
        </div>

        {obj.matched_alias_name && obj.matched_alias_name !== obj.name ? (
          <div className="text-[11px] text-base-content/45 truncate">
            {t('item.matched_alias', { alias: obj.matched_alias_name })}
          </div>
        ) : null}

        {/* Metadata subtext — element icon, weapon, rarity, or fallback to mod count */}
        <div className="relative flex items-center min-h-4 w-full text-xs text-base-content/40">
          {isDisabled && (
            <div className="absolute inset-y-0 left-0 flex items-center opacity-0 group-hover:opacity-100 transition-opacity duration-200 z-10 pointer-events-none">
              <span className="flex items-center gap-1 text-xs font-medium text-error">
                <PowerOff size={10} /> {t('item.disabled_overlay')}
              </span>
            </div>
          )}

          <div
            className={cn(
              'flex items-center gap-1.5 transition-opacity duration-200',
              isDisabled && 'group-hover:opacity-0 group-focus-within:opacity-0',
              isInactive && !isDisabled && 'text-base-content/30',
            )}
          >
            {ElementIcon && <ElementIcon size={11} className="shrink-0 text-base-content/50" />}
            {meta.weapon_type && (
              <>
                <Sword size={10} className="shrink-0 text-base-content/30" />
                <span className="truncate text-xs">{meta.weapon_type}</span>
              </>
            )}
            <WorkspaceSwitchLabel
              node={obj}
              policy={displayedSwitchPolicy}
              className="truncate text-xs"
            />
            {meta.path && !meta.weapon_type && !switchPolicy.label && (
              <span className="truncate text-xs">{formatWindowsPath(meta.path)}</span>
            )}
            {meta.rarity ? (
              <span className="flex items-center gap-0.5 text-base-content/45">
                <Star size={10} className="fill-current" />
                <span className="text-xs tabular-nums">{meta.rarity}</span>
              </span>
            ) : null}
            {meta.gender && (
              <span className="flex items-center gap-0.5">
                <Users size={10} className="text-base-content/30" />
                <span className="text-xs">{meta.gender}</span>
              </span>
            )}
          </div>
        </div>
      </div>

      {/* Selection indicator bar */}
      {isSelected && !isBulkSelected && (
        <div className="absolute right-0 top-1/2 h-8 w-1 -translate-y-1/2 rounded-l-full bg-primary" />
      )}
    </div>
  );
}

/**
 * Fix 2: React.memo with custom comparator.
 * Without this, toggling one item causes ALL rows to re-render.
 * We compare only fields that affect visual output.
 */
export default memo(
  ObjectRowItemInner,
  (prev, next) =>
    prev.obj.id === next.obj.id &&
    prev.obj.name === next.obj.name &&
    prev.obj.folder_path === next.obj.folder_path &&
    prev.obj.matched_alias_name === next.obj.matched_alias_name &&
    prev.obj.status === next.obj.status &&
    prev.obj.mod_count === next.obj.mod_count &&
    prev.obj.enabled_count === next.obj.enabled_count &&
    prev.obj.available_update_count === next.obj.available_update_count &&
    prev.obj.unsafe_mod_count === next.obj.unsafe_mod_count &&
    prev.obj.unclassified_mod_count === next.obj.unclassified_mod_count &&
    prev.obj.is_pinned === next.obj.is_pinned &&
    prev.obj.is_object_disabled === next.obj.is_object_disabled &&
    prev.obj.is_effectively_active === next.obj.is_effectively_active &&
    prev.obj.has_naming_conflict === next.obj.has_naming_conflict &&
    prev.obj.switch_state === next.obj.switch_state &&
    prev.obj.switch_reason === next.obj.switch_reason &&
    prev.obj.inactive_reason === next.obj.inactive_reason &&
    prev.obj.capabilities === next.obj.capabilities &&
    prev.obj.thumbnail_path === next.obj.thumbnail_path &&
    prev.obj.metadata === next.obj.metadata &&
    prev.activeGameId === next.activeGameId &&
    prev.activeGameModPath === next.activeGameModPath &&
    prev.isMobile === next.isMobile &&
    prev.isSelected === next.isSelected &&
    prev.isDropTarget === next.isDropTarget &&
    prev.isBulkSelected === next.isBulkSelected &&
    prev.isSwitchPending === next.isSwitchPending &&
    prev.pendingDesiredEnabled === next.pendingDesiredEnabled &&
    prev.hasHashConflict === next.hasHashConflict &&
    prev.className === next.className,
);
