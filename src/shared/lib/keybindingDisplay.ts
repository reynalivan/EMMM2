import type { ActiveKeyBinding } from '@/shared/api/tauri/bindings.gen';
import { canonicalize3dmigotoBinding } from './keybindLabels';

const KEY_SECTION_PREFIXES = ['keyswap', 'keytoggle', 'keycycle', 'key'];
const GENERIC_OBJECT_SCOPES = new Set(['other', 'unclassified', 'unknown']);

export interface SharedKeyMember {
  folderPath: string;
  modName: string;
  sectionName: string;
  scope: string | null;
}

export interface SharedKeyInfo {
  signature: string;
  totalMods: number;
  members: SharedKeyMember[];
  scopeCounts: ReadonlyMap<string, number>;
}

export interface BindingShareSummary {
  signature: string;
  totalMods: number;
  sameScopeMods: number;
  otherMembers: SharedKeyMember[];
  isSameScope: boolean;
}

/**
 * Strips common 3DMigoto section prefixes (e.g. `KeySwap_Jacket_01` -> `Jacket 01`)
 * so users see human-readable control names while retaining raw sections in tooltips.
 */
export function formatControlSectionLabel(sectionName: string): string {
  const trimmed = sectionName.trim();
  const lower = trimmed.toLowerCase();
  for (const prefix of KEY_SECTION_PREFIXES) {
    if (lower.startsWith(prefix)) {
      const rest = trimmed
        .slice(prefix.length)
        .replace(/^[_-\s]+/, '')
        .trim();
      return (rest.length > 0 ? rest : trimmed).replace(/_/g, ' ');
    }
  }
  return trimmed.replace(/_/g, ' ');
}

/** Canonicalizes a binding expression (e.g. `ctrl alt VK_K` -> `ALT+CTRL+K`) for conflict comparison. */
export function normalizeKeySignature(binding: string | null | undefined): string | null {
  const signature = canonicalize3dmigotoBinding(binding, { uppercaseJoin: true });
  return signature || null;
}

/**
 * Resolves a specific character/object scope for a binding.
 * Generic buckets like `Other` return `null` so unrelated mods are not falsely flagged as same-target.
 */
export function getBindingTargetScope(binding: ActiveKeyBinding): string | null {
  const alias = binding.matched_alias_name?.trim().toLowerCase();
  if (alias) return alias;
  const objectType = binding.object_type?.trim().toLowerCase();
  if (objectType && !GENERIC_OBJECT_SCOPES.has(objectType)) {
    return objectType;
  }
  return null;
}

/** Finds every normalized key or back combo shared by 2+ distinct active mod folders with target-scope metadata. */
export function findSharedKeys(bindings: ActiveKeyBinding[]): ReadonlyMap<string, SharedKeyInfo> {
  const membersBySignature = new Map<string, Map<string, SharedKeyMember>>();

  for (const binding of bindings) {
    const scope = getBindingTargetScope(binding);
    for (const raw of [binding.key, binding.back]) {
      const signature = normalizeKeySignature(raw);
      if (!signature) continue;
      let members = membersBySignature.get(signature);
      if (!members) {
        members = new Map<string, SharedKeyMember>();
        membersBySignature.set(signature, members);
      }
      if (!members.has(binding.folder_path)) {
        members.set(binding.folder_path, {
          folderPath: binding.folder_path,
          modName: binding.mod_name,
          sectionName: binding.section_name,
          scope,
        });
      }
    }
  }

  const shared = new Map<string, SharedKeyInfo>();
  for (const [signature, memberMap] of membersBySignature) {
    if (memberMap.size < 2) continue;
    const members = [...memberMap.values()].sort((left, right) =>
      left.modName.localeCompare(right.modName),
    );
    const scopeCounts = new Map<string, number>();
    for (const member of members) {
      if (!member.scope) continue;
      scopeCounts.set(member.scope, (scopeCounts.get(member.scope) ?? 0) + 1);
    }
    shared.set(signature, {
      signature,
      totalMods: members.length,
      members,
      scopeCounts,
    });
  }
  return shared;
}

/** Returns sharing metadata for a single binding field (`key` or `back`), or `null` if unique. */
export function getFieldShareSummary(
  binding: ActiveKeyBinding,
  rawValue: string | null | undefined,
  sharedKeys: ReadonlyMap<string, SharedKeyInfo>,
): BindingShareSummary | null {
  const signature = normalizeKeySignature(rawValue);
  if (!signature) return null;
  const info = sharedKeys.get(signature);
  if (!info || info.totalMods < 2) return null;
  const scope = getBindingTargetScope(binding);
  const sameScopeMods = scope ? (info.scopeCounts.get(scope) ?? 0) : 0;
  return {
    signature,
    totalMods: info.totalMods,
    sameScopeMods,
    otherMembers: info.members.filter((member) => member.folderPath !== binding.folder_path),
    isSameScope: sameScopeMods >= 2,
  };
}

/** Returns true when either `key` or `back` is shared with at least one other mod folder. */
export function hasSharedBinding(
  binding: ActiveKeyBinding,
  sharedKeys: ReadonlyMap<string, SharedKeyInfo>,
): boolean {
  return (
    getFieldShareSummary(binding, binding.key, sharedKeys) !== null ||
    getFieldShareSummary(binding, binding.back, sharedKeys) !== null
  );
}

/** Returns true when either `key` or `back` is shared with another mod on the same specific target scope. */
export function hasSameScopeSharedBinding(
  binding: ActiveKeyBinding,
  sharedKeys: ReadonlyMap<string, SharedKeyInfo>,
): boolean {
  return (
    Boolean(getFieldShareSummary(binding, binding.key, sharedKeys)?.isSameScope) ||
    Boolean(getFieldShareSummary(binding, binding.back, sharedKeys)?.isSameScope)
  );
}

/** Counts how many distinct active mod folders share each normalized key or back combo. */
export function findConflictingKeys(bindings: ActiveKeyBinding[]): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();
  for (const [signature, info] of findSharedKeys(bindings)) {
    counts.set(signature, info.totalMods);
  }
  return counts;
}

export function getBindingConflictCount(
  binding: ActiveKeyBinding,
  conflictCounts: ReadonlyMap<string, number>,
): number {
  let maxCount = 0;
  for (const raw of [binding.key, binding.back]) {
    const signature = normalizeKeySignature(raw);
    if (!signature) continue;
    const count = conflictCounts.get(signature) ?? 0;
    if (count > maxCount) maxCount = count;
  }
  return maxCount;
}

/**
 * Compacts plain sequential numeric cycle summaries (e.g. `0, 1, 2, 3, 4, 5, 6, 7, 8` -> `0–8 (9)`)
 * while preserving the full raw summary in `title` for hover inspection.
 */
export function formatCompactValueSummary(valueSummary: string | null | undefined): {
  text: string;
  title?: string;
} {
  const trimmed = valueSummary?.trim();
  if (!trimmed) return { text: '-' };
  const parts = trimmed.split(/\s*,\s*/);
  if (parts.length >= 3 && parts.every((part) => /^-?\d+$/.test(part))) {
    const numbers = parts.map((part) => Number.parseInt(part, 10));
    const isSequential = numbers.every(
      (num, index) => index === 0 || num === numbers[index - 1] + 1,
    );
    if (isSequential) {
      return {
        text: `${numbers[0]}–${numbers[numbers.length - 1]} (${numbers.length})`,
        title: trimmed,
      };
    }
  }
  return { text: trimmed, title: trimmed };
}

export function matchesBindingQuery(entry: ActiveKeyBinding, normalizedQuery: string): boolean {
  if (!normalizedQuery) return true;
  const cleanLabel = formatControlSectionLabel(entry.section_name);
  return [
    entry.mod_name,
    entry.folder_path,
    entry.object_type ?? '',
    entry.matched_alias_name ?? '',
    entry.section_name,
    cleanLabel,
    entry.key ?? '',
    entry.back ?? '',
    entry.value_summary ?? '',
  ].some((value) => value.toLowerCase().includes(normalizedQuery));
}
