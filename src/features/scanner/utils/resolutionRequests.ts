import type {
  DupMemberContext,
  DupScanGroup,
  DupScanMember,
  DuplicateSelection,
  ResolutionRequest,
} from '@/entities/workspace';
import { isDisabledName } from '@/shared/lib/disabledPrefix';
import { canonicalPathKey, normalizePathSlashes } from '@/shared/lib/pathKey';

export class DuplicateResolutionConflictError extends Error {
  constructor() {
    super('Duplicate choices would delete a kept folder or delete a folder more than once');
    this.name = 'DuplicateResolutionConflictError';
  }
}

/**
 * The duplicate report lets the user decide per group, but the backend resolves
 * per pair (`keepA` trashes folderB, `hardlink` links folderB onto folderA,
 * `ignore` whitelists the pair). This expands one group decision into pairs.
 */
export function buildResolutionRequests(
  selections: Map<string, DuplicateSelection>,
  groups: DupScanGroup[],
): ResolutionRequest[] {
  const requests: ResolutionRequest[] = [];

  for (const group of groups) {
    const selection = selections.get(group.groupId);
    if (!selection) {
      continue;
    }

    const members = group.members.map((member) => member.folderPath);

    if (selection.type === 'Keep' || selection.type === 'Hardlink') {
      if (selection.type === 'Hardlink' && group.confidenceScore !== 100) {
        continue;
      }
      const kept = selection.targetPath;
      if (!members.includes(kept)) {
        continue;
      }
      const action = selection.type === 'Hardlink' ? 'hardlink' : 'keepA';

      for (const member of members) {
        if (member === kept) {
          continue;
        }

        requests.push({
          groupId: group.groupId,
          action,
          folderA: kept,
          folderB: member,
        });
      }
      continue;
    }

    for (let i = 0; i < members.length; i += 1) {
      for (let j = i + 1; j < members.length; j += 1) {
        requests.push({
          groupId: group.groupId,
          action: 'ignore',
          folderA: members[i],
          folderB: members[j],
        });
      }
    }
  }

  const keepers = new Set<string>();
  const losers = new Set<string>();
  for (const request of requests) {
    if (request.action !== 'keepA' && request.action !== 'hardlink') continue;
    const keeper = canonicalPathKey(request.folderA) ?? request.folderA;
    const loser = canonicalPathKey(request.folderB) ?? request.folderB;
    if (losers.has(loser)) throw new DuplicateResolutionConflictError();
    keepers.add(keeper);
    losers.add(loser);
  }
  if ([...losers].some((loser) => keepers.has(loser))) {
    throw new DuplicateResolutionConflictError();
  }
  return requests;
}

function getMemberFolderName(folderPath: string): string {
  const normalized = normalizePathSlashes(folderPath);
  const idx = normalized.lastIndexOf('/');
  return idx >= 0 ? normalized.slice(idx + 1) : normalized;
}

export function isMemberDisabled(member: Pick<DupScanMember, 'folderPath'>): boolean {
  return isDisabledName(getMemberFolderName(member.folderPath));
}

export function buildContextMap(
  contexts: DupMemberContext[] | undefined,
): Map<string, DupMemberContext> {
  const map = new Map<string, DupMemberContext>();
  for (const ctx of contexts ?? []) {
    map.set(canonicalPathKey(ctx.folderKey) ?? ctx.folderKey, ctx);
    if (ctx.modId) {
      map.set(`id:${ctx.modId}`, ctx);
    }
  }
  return map;
}

export function getMemberCollections(
  member: Pick<DupScanMember, 'folderPath' | 'modId'>,
  contextMap: Map<string, DupMemberContext>,
): string[] {
  const pathKey = canonicalPathKey(member.folderPath) ?? member.folderPath;
  const byPath = contextMap.get(pathKey)?.collectionNames;
  if (byPath && byPath.length > 0) return byPath;
  if (member.modId) {
    const byId = contextMap.get(`id:${member.modId}`)?.collectionNames;
    if (byId && byId.length > 0) return byId;
  }
  return [];
}

/**
 * Picks the safest keeper for a 100%-exact duplicate group:
 * 1) Used in a Collection, 2) Enabled (not `DISABLED `), 3) Indexed modId, 4) Shortest clean name.
 */
export function pickRecommendedKeeper(
  group: DupScanGroup,
  contextMap: Map<string, DupMemberContext>,
): DupScanMember | null {
  if (group.confidenceScore !== 100 || group.members.length < 2) {
    return null;
  }
  let best: DupScanMember | null = null;
  let bestTuple: [number, number, number, number] = [-1, -1, -1, Number.MIN_SAFE_INTEGER];

  for (const member of group.members) {
    const inCollection = getMemberCollections(member, contextMap).length > 0 ? 1 : 0;
    const isEnabled = isMemberDisabled(member) ? 0 : 1;
    const hasModId = member.modId ? 1 : 0;
    const nameScore = -member.displayName.length;
    const tuple: [number, number, number, number] = [inCollection, isEnabled, hasModId, nameScore];
    if (compareTuples(tuple, bestTuple) > 0) {
      bestTuple = tuple;
      best = member;
    }
  }

  return best;
}

function compareTuples(a: number[], b: number[]): number {
  for (let i = 0; i < a.length; i += 1) {
    if (a[i]! !== b[i]!) return a[i]! - b[i]!;
  }
  return 0;
}

function calculateGroupExactReclaimableBytes(group: DupScanGroup): number {
  if (group.confidenceScore !== 100 || group.members.length < 2) {
    return 0;
  }
  const total = group.members.reduce((sum, m) => sum + m.totalSizeBytes, 0);
  const largest = Math.max(...group.members.map((m) => m.totalSizeBytes));
  return Math.max(0, total - largest);
}

export function calculateReportExactReclaimableBytes(groups: DupScanGroup[]): number {
  return groups.reduce((sum, group) => sum + calculateGroupExactReclaimableBytes(group), 0);
}

export function calculateSelectionSavingsBytes(
  selections: Map<string, DuplicateSelection>,
  groups: DupScanGroup[],
): number {
  let saved = 0;
  for (const group of groups) {
    const action = selections.get(group.groupId);
    if (!action || (action.type !== 'Keep' && action.type !== 'Hardlink')) {
      continue;
    }
    const kept = group.members.find((m) => m.folderPath === action.targetPath);
    if (!kept) continue;
    for (const member of group.members) {
      if (member.folderPath !== kept.folderPath) {
        saved += member.totalSizeBytes;
      }
    }
  }
  return saved;
}

export type DupConfidenceFilter = 'all' | 'high' | 'medium' | 'low';
export type DupGroupSortMode = 'savings_desc' | 'confidence_desc' | 'name_asc';

export interface DupTabCounts {
  all: number;
  high: number;
  medium: number;
  low: number;
}

export function buildGroupTabCounts(groups: DupScanGroup[]): DupTabCounts {
  let high = 0;
  let medium = 0;
  let low = 0;
  for (const g of groups) {
    if (g.confidenceScore >= 100) high += 1;
    else if (g.confidenceScore >= 70) medium += 1;
    else low += 1;
  }
  return { all: groups.length, high, medium, low };
}

function calculateGroupPotentialSavings(group: DupScanGroup): number {
  if (group.members.length < 2) return 0;
  const total = group.members.reduce((sum, m) => sum + m.totalSizeBytes, 0);
  const largest = Math.max(...group.members.map((m) => m.totalSizeBytes));
  return Math.max(0, total - largest);
}

export function filterAndSortDuplicateGroups(
  groups: DupScanGroup[],
  options: {
    confidenceFilter: DupConfidenceFilter;
    searchQuery: string;
    sortMode: DupGroupSortMode;
    hideUnsafe: boolean;
  },
): {
  safeGroups: DupScanGroup[];
  visibleGroups: DupScanGroup[];
  hiddenUnsafeCount: number;
} {
  let hiddenUnsafeCount = 0;
  const safeGroups = groups.filter((group) => {
    if (options.hideUnsafe && group.isUnsafe) {
      hiddenUnsafeCount += 1;
      return false;
    }
    return true;
  });

  const q = options.searchQuery.trim().toLowerCase();
  const filtered = safeGroups.filter((group) => {
    if (options.confidenceFilter === 'high' && group.confidenceScore < 100) return false;
    if (
      options.confidenceFilter === 'medium' &&
      (group.confidenceScore < 70 || group.confidenceScore >= 100)
    ) {
      return false;
    }
    if (options.confidenceFilter === 'low' && group.confidenceScore >= 70) return false;
    if (!q) return true;
    if (group.matchReason.toLowerCase().includes(q)) return true;
    return group.members.some(
      (member) =>
        member.displayName.toLowerCase().includes(q) || member.folderPath.toLowerCase().includes(q),
    );
  });

  const sorted = [...filtered].sort((left, right) => {
    if (options.sortMode === 'confidence_desc') {
      return (
        right.confidenceScore - left.confidenceScore ||
        calculateGroupPotentialSavings(right) - calculateGroupPotentialSavings(left)
      );
    }
    if (options.sortMode === 'name_asc') {
      const leftName = left.members[0]?.displayName ?? '';
      const rightName = right.members[0]?.displayName ?? '';
      return leftName.localeCompare(rightName);
    }
    // savings_desc (default): largest exact/potential reclaimable size first
    return (
      calculateGroupExactReclaimableBytes(right) - calculateGroupExactReclaimableBytes(left) ||
      calculateGroupPotentialSavings(right) - calculateGroupPotentialSavings(left) ||
      right.confidenceScore - left.confidenceScore
    );
  });

  return { safeGroups, visibleGroups: sorted, hiddenUnsafeCount };
}
