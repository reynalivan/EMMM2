import type {
  GameSchema,
  WorkspaceExplorer,
  WorkspaceNavigationSelection,
  WorkspacePreview,
  WorkspacePreviewResult,
  WorkspaceStructureViewModel,
} from '@/shared/api/tauri/bindings.gen';
import { demoEmptyExplorer, demoNekomataFolders, demoObjectNodes } from './workspaceFixtures';

export const demoGameSchema: GameSchema = {
  categories: [
    {
      name: 'Character',
      label: 'Characters',
      icon: 'UserRound',
      color: '#4f8cff',
      filters: [{ key: 'faction', label: 'Faction', options: ['Cunning Hares', 'Belobog'] }],
    },
    {
      name: 'Environment',
      label: 'Environment',
      icon: 'Map',
      color: '#2fbf89',
      filters: [],
    },
    {
      name: 'UI',
      label: 'Interface',
      icon: 'PanelTop',
      color: '#a855f7',
      filters: [],
    },
  ],
  filters: [],
};

function getStringField(input: unknown, key: string): string | null {
  if (typeof input !== 'object' || input === null || Array.isArray(input)) {
    return null;
  }

  const value = (input as Record<string, unknown>)[key];
  return typeof value === 'string' ? value : null;
}

function buildExplorer(selectedObjectPath: string | null): WorkspaceExplorer {
  if (selectedObjectPath !== 'Characters/Nekomata') {
    return demoEmptyExplorer;
  }

  return {
    ...demoEmptyExplorer,
    self_node_type: 'ObjectRoot',
    self_owner_object_id: 'demo-object-nekomata',
    self_owner_object_folder_path: selectedObjectPath,
    children: demoNekomataFolders,
  };
}

function buildPreview(selectedModPath: string | null): WorkspacePreview {
  const selectedNode =
    demoNekomataFolders.find((folder) => folder.path === selectedModPath) ?? null;

  return {
    selected_path: selectedNode?.path ?? null,
    selected_node: selectedNode,
    is_flat_mod_root: selectedNode?.display_mode === 'flat_mod',
    display_title: selectedNode?.display_name ?? null,
    display_subtitle: selectedNode ? 'Character / Nekomata' : null,
    mod_info_summary: selectedNode
      ? {
          actual_name: selectedNode.display_name,
          author: String(selectedNode.metadata?.author ?? 'Demo Artist'),
          version: String(selectedNode.metadata?.version ?? '1.0'),
          description: selectedNode.is_safe
            ? 'Fixture content for reviewing the existing mod details view.'
            : 'Fixture content marked unsafe so the existing safety states can be reviewed.',
          is_safe: selectedNode.is_safe,
          is_favorite: selectedNode.is_favorite,
          has_info_json: selectedNode.has_info_json,
        }
      : null,
    ini_summary: selectedNode
      ? { file_count: 2, file_names: ['Nekomata.ini', 'NekomataTextures.ini'] }
      : null,
    image_summary: selectedNode ? { image_count: 0, primary_image_path: null } : null,
    warning_summary: { state: 'none', messages: [] },
  };
}

export function buildDemoWorkspaceStructure(input: unknown): WorkspaceStructureViewModel {
  const selectedObjectPath = getStringField(input, 'selected_object_folder_path');
  const explorerSubPath = getStringField(input, 'explorer_sub_path');
  const selection: WorkspaceNavigationSelection = {
    selected_object_folder_path: selectedObjectPath,
    explorer_sub_path: explorerSubPath,
    current_path: selectedObjectPath ? selectedObjectPath.split('/') : [],
    reconciliation_status: 'unchanged',
    reconciliation_reason: null,
    affected_paths: [],
  };

  return {
    objects: demoObjectNodes,
    explorer: buildExplorer(selectedObjectPath),
    selection,
    runtime: {
      game_id: 'demo-zenless',
      source_state: { status: 'available', message: null },
      recovery_status: 'ready',
    },
  };
}

export function buildDemoWorkspacePreview(input: unknown): WorkspacePreviewResult {
  const gameId = getStringField(input, 'game_id') ?? '';
  const explorerSubPath = getStringField(input, 'explorer_sub_path');
  const selectedModPath = getStringField(input, 'selected_mod_path');
  const preview = buildPreview(selectedModPath);
  const targetMissing = Boolean(selectedModPath && !preview.selected_path);

  return {
    request_identity: {
      game_id: gameId,
      explorer_sub_path: explorerSubPath,
      selected_mod_path: selectedModPath,
    },
    context_status: 'ready',
    preview,
    selection: {
      selected_mod_path: targetMissing ? null : preview.selected_path,
      reconciliation_status: targetMissing ? 'cleared' : 'unchanged',
      reconciliation_reason: targetMissing ? 'missing_mod_path' : null,
      affected_paths: targetMissing && selectedModPath ? [selectedModPath] : [],
    },
  };
}
