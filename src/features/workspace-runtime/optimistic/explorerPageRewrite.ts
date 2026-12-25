import type { InfiniteData, QueryClient } from '@tanstack/react-query';
import type {
  WorkspaceExplorerPage,
  WorkspaceExplorerQuery,
  WorkspacePathRewrite,
} from '@/entities/workspace';
import { isDisabledName, stripDisabledPrefix } from '@/shared/lib/disabledPrefix';
import { canonicalPathKey, normalizePathSlashes } from '@/shared/lib/pathKey';

function splitParentAndName(rawPath: string): { parentKey: string; name: string } | null {
  const normalized = normalizePathSlashes(rawPath);
  const lastSlash = normalized.lastIndexOf('/');
  if (lastSlash < 0) return null;
  const parent = normalized.slice(0, lastSlash);
  const name = normalized.slice(lastSlash + 1);
  if (!name) return null;
  return {
    parentKey: canonicalPathKey(parent) ?? parent.toLowerCase(),
    name,
  };
}

interface ParsedToggleRewrite {
  rewrite: WorkspacePathRewrite;
  oldKey: string;
  oldPrefix: string;
  newFolderName: string;
  isEnabled: boolean;
}

function parseToggleRewrite(rewrite: WorkspacePathRewrite): ParsedToggleRewrite | null {
  const oldParts = splitParentAndName(rewrite.old_path);
  const newParts = splitParentAndName(rewrite.new_path);
  if (!oldParts || !newParts) return null;
  if (oldParts.parentKey !== newParts.parentKey) return null;

  const oldDisabled = isDisabledName(oldParts.name);
  const newDisabled = isDisabledName(newParts.name);
  if (oldDisabled === newDisabled) return null;

  if (
    stripDisabledPrefix(oldParts.name).toLowerCase() !==
    stripDisabledPrefix(newParts.name).toLowerCase()
  ) {
    return null;
  }

  const oldKey = canonicalPathKey(rewrite.old_path);
  if (!oldKey) return null;

  return {
    rewrite,
    oldKey,
    oldPrefix: `${oldKey}/`,
    newFolderName: newParts.name,
    isEnabled: !newDisabled,
  };
}

const handledToggleRewritesByGame = new Map<string, Set<string>>();

type PatchedToggleRewrite = WorkspacePathRewrite | { oldPath: string; newPath: string };

function toggleRewriteSignature(rewrites: ReadonlyArray<PatchedToggleRewrite>): string {
  return rewrites
    .map((rewrite) => {
      const oldPath = 'old_path' in rewrite ? rewrite.old_path : rewrite.oldPath;
      const newPath = 'new_path' in rewrite ? rewrite.new_path : rewrite.newPath;
      const oldKey = canonicalPathKey(oldPath) ?? oldPath.toLowerCase();
      const newKey = canonicalPathKey(newPath) ?? newPath.toLowerCase();
      return `${oldKey}\0${newKey}`;
    })
    .sort()
    .join('\n');
}

export function markPatchedToggleRewritesHandled(
  gameId: string,
  rewrites: ReadonlyArray<PatchedToggleRewrite>,
): void {
  if (!gameId || rewrites.length === 0) return;
  let signatures = handledToggleRewritesByGame.get(gameId);
  if (!signatures) {
    signatures = new Set<string>();
    handledToggleRewritesByGame.set(gameId, signatures);
  }
  if (signatures.size >= 128) {
    signatures.clear();
  }
  signatures.add(toggleRewriteSignature(rewrites));
}

export function consumePatchedToggleRewritesHandled(
  gameId: string,
  rewrites: ReadonlyArray<PatchedToggleRewrite>,
): boolean {
  if (!gameId || rewrites.length === 0) return false;
  const signatures = handledToggleRewritesByGame.get(gameId);
  if (!signatures || signatures.size === 0) return false;
  const signature = toggleRewriteSignature(rewrites);
  const matched = signatures.delete(signature);
  if (signatures.size === 0) {
    handledToggleRewritesByGame.delete(gameId);
  }
  return matched;
}

/**
 * Patches cached `explorer-page` infinite queries in-place for pure `DISABLED `
 * prefix toggles so single-mod switches do not refetch every loaded page.
 * Returns `false` when a full invalidation/refetch is still required.
 */
export function patchExplorerPagesForToggleRewrites(
  queryClient: QueryClient,
  rewrites: WorkspacePathRewrite[],
): boolean {
  if (rewrites.length === 0) return false;

  const parsedMap = new Map<string, ParsedToggleRewrite>();
  const oldPrefixes: string[] = [];
  for (const rewrite of rewrites) {
    const parsed = parseToggleRewrite(rewrite);
    if (!parsed) return false;
    parsedMap.set(parsed.oldKey, parsed);
    oldPrefixes.push(parsed.oldPrefix);
  }

  const entries = queryClient.getQueriesData<InfiniteData<WorkspaceExplorerPage, string | null>>({
    queryKey: ['workspace', 'mods', 'explorer-page'],
  });
  if (entries.length === 0) return true;

  for (const [queryKey, data] of entries) {
    if (!data) continue;
    const query = queryKey[3] as WorkspaceExplorerQuery | undefined;
    if (!query || query.sort_field === 'modified_at') {
      return false;
    }
    for (const page of data.pages) {
      for (const item of page.items) {
        const itemKey = canonicalPathKey(item.path);
        if (!itemKey) continue;
        if (oldPrefixes.some((prefix) => itemKey.startsWith(prefix))) {
          return false;
        }
      }
    }
  }

  for (const [queryKey, data] of entries) {
    if (!data) continue;
    let queryChanged = false;
    const nextPages = data.pages.map((page) => {
      let pageChanged = false;
      const nextItems = page.items.map((item) => {
        const itemKey = canonicalPathKey(item.path);
        const match = itemKey ? parsedMap.get(itemKey) : undefined;
        if (!match) return item;
        pageChanged = true;
        queryChanged = true;
        return {
          ...item,
          path: match.rewrite.new_path,
          folder_name: match.newFolderName,
          is_enabled: match.isEnabled,
          is_effectively_active: item.ancestor_disabled ? false : match.isEnabled,
          switch_state:
            item.switch_state === 'enabled' || item.switch_state === 'disabled'
              ? match.isEnabled
                ? ('enabled' as const)
                : ('disabled' as const)
              : item.switch_state,
        };
      });
      return pageChanged ? { ...page, items: nextItems } : page;
    });
    if (queryChanged) {
      queryClient.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey, {
        ...data,
        pages: nextPages,
      });
    }
  }

  return true;
}
