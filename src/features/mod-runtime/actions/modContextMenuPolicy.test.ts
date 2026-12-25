import type { TFunction } from 'i18next';
import { describe, expect, it, vi } from 'vitest';
import type { WorkspaceCapabilities, WorkspaceExplorerNode } from '@/entities/workspace';
import { buildModContextMenuItems } from './modContextMenuPolicy';

const capabilities: WorkspaceCapabilities = {
  can_toggle: true,
  can_rename: true,
  can_delete: true,
  can_move: true,
  can_toggle_safe: true,
  can_sync: true,
  can_enable_only_this: false,
  can_pin: true,
  can_edit_metadata: false,
  can_reveal_in_explorer: true,
  can_move_category: false,
  can_open_in_explorer: true,
};

const baseFolder = {
  is_enabled: true,
  is_favorite: false,
  is_safe: true,
  node_type: 'VariantContainer',
  can_navigate: false,
  capabilities,
} as WorkspaceExplorerNode;

const translate = ((key: string) => {
  const labels: Record<string, string> = {
    'context.favorite': 'Favorite',
    'context.unfavorite': 'Unfavorite',
  };

  return labels[key] ?? key;
}) as unknown as TFunction;

const handlers = {
  rename: () => undefined,
  toggleEnabled: () => undefined,
  toggleFavorite: () => undefined,
  delete: () => undefined,
};

describe('buildModContextMenuItems', () => {
  it.each([
    { is_favorite: false, expectedLabel: 'Favorite' },
    { is_favorite: true, expectedLabel: 'Unfavorite' },
  ])(
    'uses a localized favorite label when is_favorite=$is_favorite',
    ({ is_favorite, expectedLabel }) => {
      const items = buildModContextMenuItems(translate, { ...baseFolder, is_favorite }, handlers);
      const favoriteItem = items.find((item) => item.id === 'toggle-favorite');

      expect(favoriteItem?.label).toBe(expectedLabel);
    },
  );

  it('keeps generic custom tool actions visible when folder can open in explorer', () => {
    const items = buildModContextMenuItems(translate, baseFolder, {
      ...handlers,
      customTools: [{ id: 'tool-1', name: 'My Tool' }],
      onRunCustomTool: () => undefined,
    });

    expect(items.find((item) => item.id === 'custom-tool-tool-1')?.hidden).toBe(false);
  });

  it('shows navigate-mod-pack for ModPackRoot even when can_navigate is false', () => {
    const items = buildModContextMenuItems(
      translate,
      { ...baseFolder, node_type: 'ModPackRoot', can_navigate: false },
      { ...handlers, navigateModPack: () => undefined },
    );

    const navigateItem = items.find((item) => item.id === 'navigate-mod-pack');
    expect(navigateItem).toBeDefined();
    expect(navigateItem?.hidden).toBe(false);
  });

  it('shows inspect-conflicts only when an inspect handler is supplied', () => {
    const hiddenItems = buildModContextMenuItems(translate, baseFolder, handlers);
    expect(hiddenItems.find((item) => item.id === 'inspect-conflicts')?.hidden).toBe(true);

    const visibleItems = buildModContextMenuItems(translate, baseFolder, {
      ...handlers,
      inspectConflicts: () => undefined,
    });
    expect(visibleItems.find((item) => item.id === 'inspect-conflicts')?.hidden).toBe(false);
  });

  it('includes detected code editors when explorer open capability is allowed', () => {
    const openCodeEditor = vi.fn();
    const items = buildModContextMenuItems(translate, baseFolder, {
      ...handlers,
      detectedCodeEditors: [{ id: 'vs_code', label: 'VS Code', executable: 'C:/Tools/Code.exe' }],
      openCodeEditor,
    });

    const editorItem = items.find((item) => item.id === 'open-code-editor-vs_code');
    expect(editorItem).toBeDefined();
    editorItem?.onClick();
    expect(openCodeEditor).toHaveBeenCalledWith('vs_code');

    const blockedItems = buildModContextMenuItems(
      translate,
      {
        ...baseFolder,
        capabilities: { ...baseFolder.capabilities, can_open_in_explorer: false },
      },
      {
        ...handlers,
        detectedCodeEditors: [{ id: 'vs_code', label: 'VS Code', executable: 'C:/Tools/Code.exe' }],
        openCodeEditor,
      },
    );
    expect(blockedItems.find((item) => item.id === 'open-code-editor-vs_code')).toBeUndefined();
  });

  it('shows glossy-skin action only when handler is supplied and folder can open in explorer', () => {
    const hiddenItems = buildModContextMenuItems(translate, baseFolder, handlers);
    expect(hiddenItems.find((item) => item.id === 'glossy-skin')?.hidden).toBe(true);

    const visibleItems = buildModContextMenuItems(translate, baseFolder, {
      ...handlers,
      openGlossySkin: () => undefined,
    });
    expect(visibleItems.find((item) => item.id === 'glossy-skin')?.hidden).toBe(false);

    const blockedItems = buildModContextMenuItems(
      translate,
      {
        ...baseFolder,
        capabilities: { ...baseFolder.capabilities, can_open_in_explorer: false },
      },
      {
        ...handlers,
        openGlossySkin: () => undefined,
      },
    );
    expect(blockedItems.find((item) => item.id === 'glossy-skin')?.hidden).toBe(true);
  });
});
