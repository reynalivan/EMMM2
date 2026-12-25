import { describe, expect, it } from 'vitest';
import { QueryClient, type InfiniteData } from '@tanstack/react-query';
import type {
  WorkspaceExplorerNode,
  WorkspaceExplorerPage,
  WorkspaceExplorerQuery,
} from '@/entities/workspace';
import {
  consumePatchedToggleRewritesHandled,
  markPatchedToggleRewritesHandled,
  patchExplorerPagesForToggleRewrites,
} from './explorerPageRewrite';

function makeNode(overrides: Partial<WorkspaceExplorerNode>): WorkspaceExplorerNode {
  return {
    node_type: 'mod',
    classification_reasons: [],
    id: 'mod-1',
    owner_object_id: 'obj-1',
    owner_object_folder_path: 'E:/Mods/Char',
    name: 'SkinA',
    folder_name: 'SkinA',
    path: 'E:/Mods/Char/SkinA',
    filesystem_identity: null,
    is_enabled: true,
    is_directory: true,
    thumbnail_path: null,
    modified_at: 100,
    size_bytes: 10,
    has_info_json: false,
    is_favorite: false,
    is_misplaced: false,
    is_safe: true,
    is_safety_classified: true,
    contains_safe_mods: true,
    contains_unsafe_mods: false,
    metadata: null,
    category: null,
    conflict_group_id: null,
    conflict_state: null,
    warnings: [],
    node_kind: 'terminal_mod',
    display_mode: 'flat_mod',
    type_chip: null,
    display_name: 'SkinA',
    is_effectively_active: true,
    ancestor_disabled: false,
    inactive_reason: null,
    warning_state: 'none',
    primary_warning: null,
    switch_state: 'enabled',
    switch_reason: null,
    switch_policy_key: 'mod',
    capabilities: {
      can_toggle: true,
      can_rename: true,
      can_delete: true,
      can_move: true,
      can_toggle_safe: true,
      can_sync: true,
      can_enable_only_this: true,
      can_pin: true,
      can_edit_metadata: true,
      can_reveal_in_explorer: true,
      can_move_category: true,
      can_open_in_explorer: true,
    },
    can_navigate: true,
    ...overrides,
  };
}

function makeQuery(
  sort_field: WorkspaceExplorerQuery['sort_field'] = 'name',
): WorkspaceExplorerQuery {
  return {
    game_id: 'g1',
    explorer_sub_path: null,
    search_query: null,
    sort_field,
    sort_order: 'asc',
    safety_filter: 'all',
  };
}

describe('patchExplorerPagesForToggleRewrites', () => {
  it('patches matching explorer page nodes in-place for pure toggle rewrites', () => {
    const client = new QueryClient();
    const query = makeQuery('name');
    const key = ['workspace', 'mods', 'explorer-page', query] as const;
    client.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(key, {
      pageParams: [null],
      pages: [
        {
          items: [makeNode({})],
          next_cursor: null,
          total_matching: 1,
          query_fingerprint: 'fp',
          listing_revision: 'rev-1',
        },
      ],
    });

    const patched = patchExplorerPagesForToggleRewrites(client, [
      { old_path: 'E:/Mods/Char/SkinA', new_path: 'E:/Mods/Char/DISABLED SkinA' },
    ]);

    expect(patched).toBe(true);
    const updated = client.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(key);
    expect(updated?.pages[0].items[0]).toMatchObject({
      path: 'E:/Mods/Char/DISABLED SkinA',
      folder_name: 'DISABLED SkinA',
      is_enabled: false,
      is_effectively_active: false,
      switch_state: 'disabled',
    });

    const reEnabled = patchExplorerPagesForToggleRewrites(client, [
      { old_path: 'E:/Mods/Char/DISABLED SkinA', new_path: 'E:/Mods/Char/SkinA' },
    ]);
    expect(reEnabled).toBe(true);
    const restored = client.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(key);
    expect(restored?.pages[0].items[0]).toMatchObject({
      path: 'E:/Mods/Char/SkinA',
      folder_name: 'SkinA',
      is_enabled: true,
      is_effectively_active: true,
      switch_state: 'enabled',
    });
  });

  it('returns false when sort_field is modified_at', () => {
    const client = new QueryClient();
    const key = ['workspace', 'mods', 'explorer-page', makeQuery('modified_at')] as const;
    client.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(key, {
      pageParams: [null],
      pages: [
        {
          items: [makeNode({})],
          next_cursor: null,
          total_matching: 1,
          query_fingerprint: 'fp',
          listing_revision: 'rev-1',
        },
      ],
    });

    const patched = patchExplorerPagesForToggleRewrites(client, [
      { old_path: 'E:/Mods/Char/SkinA', new_path: 'E:/Mods/Char/DISABLED SkinA' },
    ]);

    expect(patched).toBe(false);
  });

  it('tracks handled toggle rewrites once across snake_case and camelCase keys', () => {
    markPatchedToggleRewritesHandled('game-1', [
      { old_path: 'E:/Mods/Char/SkinA', new_path: 'E:/Mods/Char/DISABLED SkinA' },
    ]);

    expect(
      consumePatchedToggleRewritesHandled('game-2', [
        { oldPath: 'E:/Mods/Char/SkinA', newPath: 'E:/Mods/Char/DISABLED SkinA' },
      ]),
    ).toBe(false);
    expect(
      consumePatchedToggleRewritesHandled('game-1', [
        { oldPath: 'e:\\mods\\char\\SkinA', newPath: 'e:\\mods\\char\\DISABLED SkinA' },
      ]),
    ).toBe(true);
    expect(
      consumePatchedToggleRewritesHandled('game-1', [
        { old_path: 'E:/Mods/Char/SkinA', new_path: 'E:/Mods/Char/DISABLED SkinA' },
      ]),
    ).toBe(false);
  });
});
