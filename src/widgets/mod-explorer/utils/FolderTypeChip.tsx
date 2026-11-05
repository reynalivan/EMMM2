import { Folder, Layers, Package, type LucideIcon } from 'lucide-react';
import type { TFunction } from 'i18next';
import type { WorkspaceTypeChip } from '@/entities/workspace';

export interface FolderTypeChipView {
  label: string;
  className: string;
  icon: LucideIcon;
}

export function getFolderTypeChip(
  typeChip: WorkspaceTypeChip | null,
  t: TFunction,
  variant: 'card' | 'row',
): FolderTypeChipView | null {
  if (typeChip === 'mod_pack') {
    return {
      label: t('card.mod_pack'),
      className:
        variant === 'card'
          ? 'bg-base-100/95 text-base-content/75'
          : 'bg-base-200 text-base-content/70',
      icon: Package,
    };
  }

  if (typeChip === 'variant') {
    return {
      label: t('card.variants'),
      className:
        variant === 'card'
          ? 'bg-base-100/95 text-base-content/75'
          : 'bg-base-200 text-base-content/70',
      icon: Layers,
    };
  }

  if (typeChip === 'flat_mod') {
    return {
      label: t('card.flat_mod'),
      className:
        variant === 'card'
          ? 'bg-base-100/95 text-base-content/75'
          : 'bg-base-200 text-base-content/70',
      icon: Folder,
    };
  }

  return null;
}
