import type { RandomizerScope, StableCategory } from '../../shared/api/tauri/bindings';
import {
  buildRefreshDescriptor,
  buildRuntimeMutationDescriptor,
} from '@/features/workspace-runtime/@x/randomizer';
import type { WorkspaceImpact } from '@/entities/workspace';

export const RANDOMIZER_CATEGORIES: ReadonlyArray<{
  value: StableCategory;
  translationKey: 'character' | 'weapon' | 'ui' | 'other';
}> = [
  { value: 'Character', translationKey: 'character' },
  { value: 'Weapon', translationKey: 'weapon' },
  { value: 'UI', translationKey: 'ui' },
  { value: 'Other', translationKey: 'other' },
];

export function defaultScope(): RandomizerScope {
  return { categories: ['Character'], include_unclassified: false };
}

export function categoryLabel(objectType: string | null, t: (key: string) => string): string {
  switch (objectType) {
    case 'Character':
      return t('randomizer.scope_character');
    case 'Weapon':
      return t('randomizer.scope_weapon');
    case 'UI':
      return t('randomizer.scope_ui');
    case 'Other':
      return t('randomizer.scope_other');
    default:
      return t('randomizer.scope_unclassified');
  }
}

export function buildBackupCollectionName(): string {
  const now = new Date();
  const yyyy = now.getFullYear();
  const mm = String(now.getMonth() + 1).padStart(2, '0');
  const dd = String(now.getDate()).padStart(2, '0');
  const hh = String(now.getHours()).padStart(2, '0');
  const min = String(now.getMinutes()).padStart(2, '0');
  return `Backup before shuffle ${yyyy}-${mm}-${dd} ${hh}:${min}`;
}

export function proposalSlotKey(item: { object_id: string; target_skin?: string | null }): string {
  return `${item.object_id}::${(item.target_skin ?? '').trim().toLowerCase()}`;
}

export function lockedObjectIds(lockedSlotKeys: ReadonlySet<string>): string[] {
  return [...new Set([...lockedSlotKeys].map((key) => key.split('::')[0] ?? key))];
}

export function buildRandomizerRefreshDescriptor(impact: WorkspaceImpact) {
  if (impact.refresh_scopes.length > 0) {
    return buildRefreshDescriptor(impact.refresh_scopes);
  }

  return buildRuntimeMutationDescriptor(['folderSwitch', 'collectionsCatalog']);
}
