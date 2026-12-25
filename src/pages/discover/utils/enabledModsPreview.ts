import { commands } from '@/shared/api/tauri/bindings';

export interface EnabledModSummary {
  path: string;
  name: string;
}

/**
 * Queries currently enabled terminal mods directly under a target object folder
 * so the exclusive-enable confirmation dialog can list exactly what will be
 * turned off before mutating active state.
 */
export async function fetchEnabledModsUnderObject(
  gameId: string,
  objectFolderPath: string,
  excludePath?: string | null,
): Promise<EnabledModSummary[]> {
  if (!gameId || !objectFolderPath || typeof commands.getWorkspaceExplorerPage !== 'function') {
    return [];
  }

  const normalizedExclude = excludePath?.toLowerCase() ?? null;
  const enabled: EnabledModSummary[] = [];
  let cursor: string | null = null;
  let pages = 0;

  while (pages < 5) {
    pages += 1;
    const page = await commands.getWorkspaceExplorerPage({
      query: {
        game_id: gameId,
        explorer_sub_path: objectFolderPath,
        search_query: null,
        sort_field: 'name',
        sort_order: 'asc',
        safety_filter: 'all',
      },
      cursor,
      page_size: 200,
    });

    for (const node of page?.items ?? []) {
      if (node.node_kind !== 'terminal_mod') continue;
      if (!node.is_enabled && !node.is_effectively_active) continue;
      if (normalizedExclude && node.path.toLowerCase() === normalizedExclude) continue;
      enabled.push({
        path: node.path,
        name: node.display_name || node.name || node.folder_name,
      });
    }

    if (!page?.next_cursor) break;
    cursor = page.next_cursor;
  }

  return enabled;
}
