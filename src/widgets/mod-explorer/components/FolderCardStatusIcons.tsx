import { AlertTriangle, ArrowUpCircle, Copy, Folder } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ComponentType } from 'react';

interface TypeChipInfo {
  label: string;
  icon: ComponentType<{ size?: number; 'aria-hidden'?: boolean | 'true' | 'false' }>;
}

interface FolderCardStatusIconsProps {
  isCompact: boolean;
  isLockedByParent: boolean;
  hasUpdate: boolean;
  hasNamingConflict: boolean;
  hasConflict: boolean;
  isMisplaced: boolean;
  warnings: string[];
  primaryWarningText: string | null;
  typeChip: TypeChipInfo | null;
  canNavigate: boolean;
  isConflictGroup: boolean;
}

export function FolderCardStatusIcons({
  isCompact,
  hasUpdate,
  hasNamingConflict,
  hasConflict,
  isMisplaced,
  warnings,
  primaryWarningText,
  typeChip,
  canNavigate,
  isConflictGroup,
}: FolderCardStatusIconsProps) {
  const { t } = useTranslation(['grid', 'common']);
  const iconTone = isCompact ? 'text-base-content/70' : 'text-white/75';
  const navTone = isCompact ? 'text-base-content/65' : 'text-white/70';
  const iconBox = isCompact ? 'h-6 w-6' : 'h-8 w-8';

  const showCorrupt =
    isCompact && (isMisplaced || (!hasNamingConflict && !hasConflict && warnings.length > 0));
  const primaryCompactBadge = !isCompact
    ? null
    : showCorrupt
      ? 'corrupt'
      : hasNamingConflict
        ? 'name-conflict'
        : hasConflict
          ? 'hash-conflict'
          : hasUpdate
            ? 'update'
            : null;

  return (
    <div className="relative z-10 flex items-center gap-0.5">
      {primaryCompactBadge === 'update' && (
        <span
          role="img"
          aria-label={t('card.update_available')}
          className="tooltip tooltip-top flex h-6 w-6 items-center justify-center text-primary"
          data-tip={t('card.update_available_title')}
        >
          <ArrowUpCircle size={12} aria-hidden="true" />
        </span>
      )}
      {primaryCompactBadge === 'name-conflict' && (
        <span
          role="img"
          aria-label={t('card.name_conflict')}
          className="tooltip tooltip-top flex h-6 w-6 items-center justify-center text-warning"
          data-tip={t('card.name_conflict_title')}
        >
          <AlertTriangle size={12} aria-hidden="true" />
        </span>
      )}
      {primaryCompactBadge === 'hash-conflict' && (
        <span
          role="img"
          aria-label={t('card.shared_hash')}
          className="tooltip tooltip-top flex h-6 w-6 items-center justify-center text-info"
          data-tip={t('card.hash_conflict_title')}
        >
          <Copy size={12} aria-hidden="true" />
        </span>
      )}
      {primaryCompactBadge === 'corrupt' && (
        <span
          role="img"
          aria-label={t('badges.corrupt')}
          className="tooltip tooltip-top flex h-6 w-6 items-center justify-center text-error"
          data-tip={
            isMisplaced
              ? t('card.misplaced_title')
              : primaryWarningText || warnings.join('\n') || t('card.corrupt_ini_title')
          }
        >
          <AlertTriangle size={12} aria-hidden="true" />
        </span>
      )}
      {typeChip && (
        <span
          role="img"
          aria-label={typeChip.label}
          className={`tooltip tooltip-top relative z-50 flex ${iconBox} items-center justify-center ${iconTone} opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100`}
          data-tip={typeChip.label}
        >
          <typeChip.icon size={isCompact ? 13 : 14} aria-hidden="true" />
        </span>
      )}
      {canNavigate && !isConflictGroup && (
        <span
          className={`tooltip tooltip-top relative z-50 flex ${iconBox} items-center justify-center ${navTone} opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100`}
          data-tip={t('card.directory_navigate_hint')}
        >
          <Folder size={isCompact ? 14 : 16} aria-hidden="true" />
        </span>
      )}
    </div>
  );
}
