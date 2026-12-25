import type { CanonicalClassificationCatalogEntry } from '@/shared/api/tauri/bindings';
import type { ObjectSummary } from '@/entities/game-object';

export interface DiscoverTargetMatchInput {
  name?: string | null;
  category_name?: string | null;
  subcategory_name?: string | null;
  mapped_category?: string | null;
  tags?: string[] | null;
  file_names?: string[] | null;
  archive_entries?: string[] | null;
  description_html?: string | null;
  description_lines?: string[] | null;
}

export type TargetMatchSource =
  'subcategory' | 'archive' | 'title' | 'filename' | 'tag' | 'description';

export interface TargetRecommendation {
  kind: 'object' | 'catalog';
  object?: ObjectSummary;
  catalogEntry?: CanonicalClassificationCatalogEntry;
  score: number;
  source: TargetMatchSource;
}

const GENERIC_CATEGORIES = new Set([
  'skin',
  'skins',
  'character',
  'characters',
  'weapon',
  'weapons',
  'ui',
  'gui',
  'hud',
  'other',
  'misc',
  'other/misc',
  'gameplay',
  'audio',
  'effect',
  'effects',
  'utility',
  'utilities',
  'tool',
  'tools',
  'mod',
  'mods',
  'overhaul',
  'collections',
  'cutscenes',
]);

function normalizeText(value: string): string {
  return value
    .replace(/\s*\(.*?\)\s*/g, ' ')
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2')
    .replace(/[_/\\.-]+/g, ' ')
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function stripFileExtension(name: string): string {
  const trimmed = name.trim();
  const dot = trimmed.lastIndexOf('.');
  return dot > 0 ? trimmed.slice(0, dot) : trimmed;
}

function stripHtmlToText(html: string): string {
  return html
    .replace(/<script[\s\S]*?<\/script>/gi, ' ')
    .replace(/<style[\s\S]*?<\/style>/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&amp;/gi, '&')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/\s+/g, ' ')
    .trim();
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function containsWholePhrase(haystack: string, phrase: string): boolean {
  if (!haystack || !phrase) return false;
  const pattern = new RegExp(`(?:^|\\s)${escapeRegExp(phrase)}(?:$|\\s)`);
  return pattern.test(haystack);
}

interface CandidateSignals {
  subCat: string;
  rawCat: string;
  modName: string;
  tags: string[];
  fileNames: string[];
  archiveSegments: string[];
  description: string;
  preferredType: string | null;
}

function buildSignals(mod: DiscoverTargetMatchInput): CandidateSignals {
  const subCat = normalizeText(mod.subcategory_name ?? '');
  const rawCat = normalizeText(mod.category_name ?? '');
  const modName = normalizeText(mod.name ?? '');
  const tags = (mod.tags ?? [])
    .map((tag) => normalizeText(tag))
    .filter((tag) => tag.length >= 2 && !GENERIC_CATEGORIES.has(tag));
  const fileNames = (mod.file_names ?? [])
    .map((name) => normalizeText(stripFileExtension(name)))
    .filter((name) => name.length >= 2);
  const archiveSegments = (mod.archive_entries ?? [])
    .slice(0, 80)
    .flatMap((entry) => entry.split(/[\\/]+/))
    .map((seg) => normalizeText(stripFileExtension(seg)))
    .filter((seg) => seg.length >= 2);
  const rawDesc = [
    mod.description_html ? stripHtmlToText(mod.description_html) : '',
    ...(mod.description_lines ?? []),
  ]
    .join(' ')
    .slice(0, 1500);
  const description = normalizeText(rawDesc);

  return {
    subCat,
    rawCat,
    modName,
    tags,
    fileNames,
    archiveSegments,
    description,
    preferredType: mod.mapped_category ?? null,
  };
}

function scoreAlias(
  rawAlias: string,
  signals: CandidateSignals,
  entityType: string | null,
  isCatalogFallback: boolean,
): { score: number; source: TargetMatchSource; normalizedLen: number } | null {
  const clean = normalizeText(rawAlias);
  if (clean.length < 2) return null;

  let score = 0;
  let source: TargetMatchSource = 'title';

  if (signals.subCat && signals.subCat === clean) {
    score = 100;
    source = 'subcategory';
  } else if (
    signals.rawCat &&
    !GENERIC_CATEGORIES.has(signals.rawCat) &&
    signals.rawCat === clean
  ) {
    score = 95;
    source = 'subcategory';
  } else if (signals.archiveSegments.some((seg) => seg === clean)) {
    score = 92;
    source = 'archive';
  } else if (signals.subCat && clean.length >= 3 && containsWholePhrase(signals.subCat, clean)) {
    score = 90;
    source = 'subcategory';
  } else if (
    clean.length >= 3 &&
    signals.archiveSegments.some((seg) => containsWholePhrase(seg, clean))
  ) {
    score = 88;
    source = 'archive';
  } else if (signals.modName && clean.length >= 3 && containsWholePhrase(signals.modName, clean)) {
    score = 85;
    source = 'title';
  } else if (
    clean.length >= 3 &&
    signals.fileNames.some((fileName) => containsWholePhrase(fileName, clean))
  ) {
    score = 82;
    source = 'filename';
  } else if (signals.tags.some((tag) => tag === clean)) {
    score = 80;
    source = 'tag';
  } else if (
    signals.description &&
    clean.length >= 3 &&
    containsWholePhrase(signals.description, clean)
  ) {
    score = 68;
    source = 'description';
  } else if (
    !isCatalogFallback &&
    signals.modName &&
    clean.length >= 4 &&
    signals.modName.includes(clean)
  ) {
    score = 65;
    source = 'title';
  }

  if (score === 0) return null;
  if (signals.preferredType && (entityType || 'Other') === signals.preferredType) {
    score += 5;
  }

  return { score, source, normalizedLen: clean.length };
}

/**
 * Resolves the best target match using subcategory, archive ZIP preview entries,
 * title, filename, tags, and description (comments are intentionally ignored as
 * primary drivers to avoid false hits). Falls back to the canonical catalog when
 * no local library object matches yet.
 */
export function resolveTargetRecommendation(
  mod: DiscoverTargetMatchInput | null | undefined,
  objects: ObjectSummary[],
  catalogEntries: CanonicalClassificationCatalogEntry[] = [],
): TargetRecommendation | null {
  if (!mod) return null;
  const signals = buildSignals(mod);

  let bestObj: {
    object: ObjectSummary;
    score: number;
    source: TargetMatchSource;
    normalizedLen: number;
  } | null = null;

  for (const obj of objects) {
    const names = [obj.name];
    if (obj.matched_alias_name) names.push(obj.matched_alias_name);

    for (const candidateName of names) {
      const hit = scoreAlias(candidateName, signals, obj.object_type, false);
      if (!hit) continue;
      if (
        !bestObj ||
        hit.score > bestObj.score ||
        (hit.score === bestObj.score && hit.normalizedLen > bestObj.normalizedLen)
      ) {
        bestObj = { object: obj, ...hit };
      }
    }
  }

  if (bestObj && bestObj.score >= 65) {
    return {
      kind: 'object',
      object: bestObj.object,
      score: bestObj.score,
      source: bestObj.source,
    };
  }

  if (catalogEntries.length === 0) return null;

  let bestCat: {
    catalogEntry: CanonicalClassificationCatalogEntry;
    score: number;
    source: TargetMatchSource;
    normalizedLen: number;
  } | null = null;

  for (const entry of catalogEntries) {
    const names = [entry.name, ...entry.aliases];
    for (const candidateName of names) {
      const hit = scoreAlias(candidateName, signals, entry.category, true);
      if (!hit) continue;
      if (
        !bestCat ||
        hit.score > bestCat.score ||
        (hit.score === bestCat.score && hit.normalizedLen > bestCat.normalizedLen)
      ) {
        bestCat = { catalogEntry: entry, ...hit };
      }
    }
  }

  if (!bestCat || bestCat.score < 80) return null;

  const existingObject = objects.find(
    (obj) => obj.matched_entry_key === bestCat.catalogEntry.entryKey,
  );
  if (existingObject) {
    return {
      kind: 'object',
      object: existingObject,
      score: bestCat.score,
      source: bestCat.source,
    };
  }

  return {
    kind: 'catalog',
    catalogEntry: bestCat.catalogEntry,
    score: bestCat.score,
    source: bestCat.source,
  };
}

export function recommendTargetObject(
  mod: DiscoverTargetMatchInput | null | undefined,
  objects: ObjectSummary[],
): ObjectSummary | null {
  const match = resolveTargetRecommendation(mod, objects);
  return match?.kind === 'object' ? (match.object ?? null) : null;
}
