import { commands } from '@/shared/api/tauri/bindings';

export interface GameModTarget {
  folderPath: string;
  name: string;
}

/**
 * Fetches terminal mod folders for a game using paginated workspace explorer queries.
 */
export async function fetchGameModTargets(gameId: string, maxPages = 10): Promise<GameModTarget[]> {
  if (!gameId || typeof commands.getWorkspaceExplorerPage !== 'function') {
    return [];
  }

  const results: GameModTarget[] = [];
  const seen = new Set<string>();
  let cursor: string | null = null;
  let pages = 0;

  while (pages < maxPages) {
    pages += 1;
    const page = await commands.getWorkspaceExplorerPage({
      query: {
        game_id: gameId,
        explorer_sub_path: null,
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
      const key = node.path.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      results.push({
        folderPath: node.path,
        name: node.display_name || node.name || node.folder_name,
      });
    }

    if (!page?.next_cursor) break;
    cursor = page.next_cursor;
  }

  return results;
}
