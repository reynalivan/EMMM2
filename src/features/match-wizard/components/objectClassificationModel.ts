import type {
  CanonicalClassificationCatalogEntry,
  GameSchema,
  JsonValue,
  ObjectClassificationDecision,
  StableCategory,
} from '../../../shared/api/tauri/bindings.gen';
import type { ObjectClassificationLaunchRequest } from '@/features/import-batches/@x/match-wizard';
import { STABLE_CATEGORIES } from '../utils/importBatchDisplay';

export const CATEGORIES = STABLE_CATEGORIES;

export type Draft = {
  selected: boolean;
  mode: 'canonical' | 'manual';
  canonicalEntryKey: string | null;
  category: StableCategory;
  subCategory: string | null;
  metadata: JsonValue;
};

export type LaunchOwner = {
  generation: number;
  request: ObjectClassificationLaunchRequest;
  completed: boolean;
};

export function completeLaunch(owner: LaunchOwner, result: 'applied' | 'cancelled') {
  if (owner.completed) return;
  owner.completed = true;
  owner.request.onComplete?.(result);
}

export function isJsonObject(value: JsonValue): value is Record<string, JsonValue> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const INTERNAL_METADATA_KEY_RE =
  /^(catalog_|.*_commit$|.*_provenance$|.*_verified_at$|.*_source$|.*_hash$|.*_url$|.*_id$)/i;

export function isDisplayableMetadataKey(key: string): boolean {
  return !INTERNAL_METADATA_KEY_RE.test(key);
}

export function metadataChips(
  entry: CanonicalClassificationCatalogEntry,
  schema: GameSchema | null,
) {
  const entryMetadata = entry.metadata;
  if (!isJsonObject(entryMetadata)) return [];
  const category = schema?.categories.find((candidate) => candidate.name === entry.category);
  const configured =
    category?.filters
      ?.map((filter) => ({ label: filter.label, value: entryMetadata[filter.key] }))
      .filter((item): item is { label: string; value: JsonValue } => item.value !== undefined) ??
    [];
  if (configured.length > 0) {
    return configured.map((item) => ({ label: item.label, value: String(item.value) }));
  }
  return Object.entries(entryMetadata)
    .filter(
      ([key, value]) =>
        isDisplayableMetadataKey(key) && ['string', 'number', 'boolean'].includes(typeof value),
    )
    .slice(0, 3)
    .map(([label, value]) => ({ label, value: String(value) }));
}

export function canonicalDecision(entryKey: string): ObjectClassificationDecision {
  return { kind: 'canonical', entryKey };
}

export function manualDecision(draft: Draft): ObjectClassificationDecision {
  return {
    kind: 'manual',
    category: draft.category,
    subCategory: draft.subCategory,
    metadata: draft.metadata,
  };
}
