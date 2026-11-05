import { AlertTriangle, Copy, Folder, Star } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceExplorerNode } from '@/entities/workspace';

const THUMBNAIL_BLEND_MASK =
  'linear-gradient(to bottom, #000 0%, #000 calc(100% - 32px), rgb(0 0 0 / 0.28) 100%)';

interface FolderCardThumbnailProps {
  folder: WorkspaceExplorerNode;
  thumbnailSrc: string | null;
  thumbLoading: boolean;
  imgLoaded: boolean;
  imgError: boolean;
  isActive?: boolean;
  isSelected: boolean;
  isHiddenByMask: boolean;
  isLockedByParent: boolean;
  hasConflict: boolean;
  hasNamingConflict: boolean;
  primaryWarningText: string | null;
  mutationsDisabled: boolean;
  onImageError: () => void;
  onImageLoaded: () => void;
  onToggleFavorite: () => void;
  onToggleSelection: (isShift: boolean) => void;
}

export default function FolderCardThumbnail({
  folder,
  thumbnailSrc,
  thumbLoading,
  imgLoaded,
  imgError,
  isActive = false,
  isSelected,
  isHiddenByMask,
  isLockedByParent,
  hasConflict,
  hasNamingConflict,
  primaryWarningText,
  mutationsDisabled,
  onImageError,
  onImageLoaded,
  onToggleFavorite,
  onToggleSelection,
}: FolderCardThumbnailProps) {
  const { t } = useTranslation(['grid', 'common']);
  const isConflictGroup = Boolean(hasNamingConflict && folder.conflict_group_id);

  return (
    <div
      className={`relative z-10 flex aspect-square items-center justify-center overflow-hidden bg-transparent group ${isSelected ? 'rounded-t-none' : 'rounded-t-xl'}`}
    >
      {(thumbLoading || (thumbnailSrc && !imgLoaded && !imgError)) && (
        <div className="absolute inset-0 skeleton bg-base-300" />
      )}

      {thumbnailSrc ? (
        <img
          src={thumbnailSrc}
          alt=""
          decoding="async"
          className={`h-full w-full object-cover transition-opacity duration-200 motion-reduce:transition-none
            ${imgLoaded ? (isSelected ? 'opacity-100' : 'opacity-90 group-hover:opacity-100') : 'opacity-0'}
            ${isHiddenByMask ? 'blur-xl' : ''}
          `}
          style={{ maskImage: THUMBNAIL_BLEND_MASK, WebkitMaskImage: THUMBNAIL_BLEND_MASK }}
          draggable={false}
          onError={onImageError}
          onLoad={onImageLoaded}
        />
      ) : (
        <Folder
          size={40}
          className={`transition-colors duration-300
            ${isSelected ? 'text-primary' : 'text-base-content/15 group-hover:text-base-content/30'}
            ${isHiddenByMask ? 'blur-lg' : ''}`}
        />
      )}

      {isLockedByParent && (
        <div
          className="absolute left-2 top-10 z-10 rounded-md bg-black/65 px-2 py-1 text-xs font-medium text-white/90"
          title={t('card.disabled_by_parent')}
        >
          {t('common:status.disabled')}
        </div>
      )}

      {!isConflictGroup && (
        <button
          onClick={(event) => {
            event.stopPropagation();
            onToggleFavorite();
          }}
          className={`absolute left-1.5 top-1.5 z-10 rounded-full p-1 transition-[color,opacity,transform] duration-150
           ${
             folder.is_favorite
               ? 'text-warning opacity-100'
               : isActive
                 ? 'text-base-content/65 opacity-100 hover:text-warning'
                 : 'text-base-content/45 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100 hover:text-warning'
           }
         `}
          title={t(folder.is_favorite ? 'card.unfavorite' : 'card.favorite')}
          disabled={mutationsDisabled}
        >
          <Star
            size={16}
            className={`drop-shadow-sm ${folder.is_favorite ? 'fill-current' : ''}`}
          />
        </button>
      )}

      {folder.is_misplaced && (
        <div
          className="absolute bottom-2 right-2 rounded-md bg-base-100/95 p-1.5 text-error"
          title={t('card.misplaced_title')}
        >
          <AlertTriangle size={14} />
        </div>
      )}

      {(hasNamingConflict || hasConflict) && (
        <div className="absolute bottom-1.5 left-1.5 z-10 flex items-center rounded-md border border-base-content/10 bg-base-100/90 p-0.5 shadow-sm">
          {hasNamingConflict && (
            <div
              role="img"
              aria-label={t('card.name_conflict')}
              className="flex h-5 w-5 items-center justify-center rounded-sm text-warning"
              title={t('card.name_conflict_title')}
            >
              <AlertTriangle size={10} />
            </div>
          )}
          {hasNamingConflict && hasConflict && <span className="h-3 w-px bg-base-content/15" />}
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

      {!hasNamingConflict && !hasConflict && folder.warnings.length > 0 && (
        <div
          className="absolute bottom-2 left-2 z-10 flex items-center gap-1 rounded-md bg-base-100/95 px-2 py-1 text-error"
          title={primaryWarningText || folder.warnings.join('\n') || t('card.corrupt_ini_title')}
        >
          <AlertTriangle size={14} />
          <span className="text-[11px] font-medium">{t('badges.corrupt')}</span>
        </div>
      )}

      {!isConflictGroup && (
        <div
          className={`absolute right-1.5 top-1.5 z-20 transition-opacity duration-150
          ${isSelected ? 'opacity-100' : 'opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100'}`}
        >
          <input
            type="checkbox"
            className="checkbox checkbox-primary border-2 shadow-sm bg-base-100"
            checked={isSelected}
            onChange={(event) => {
              event.stopPropagation();
              const isShift = event.nativeEvent instanceof MouseEvent && event.nativeEvent.shiftKey;
              onToggleSelection(isShift);
            }}
            onClick={(event) => event.stopPropagation()}
          />
        </div>
      )}
    </div>
  );
}
