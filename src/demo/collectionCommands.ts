import type {
  ApplyPreview,
  ApplyResult,
  CollectionPreview,
  CollectionRuntimeSnapshot,
  CollectionRuntimeDescriptor,
  PreviewTreeNode,
  ProjectedCollectionState,
} from '@/shared/api/tauri/bindings.gen';
import { demoCollections } from './collectionData';
import { getDemoCollectionPreview } from './collectionPreviewData';
import { handled, type DemoCommandResult } from './commandResult';

let activeId: string | null = 'demo-collection-story';
let partial = false;
let liveTree: PreviewTreeNode[] | null = null;
let collectionsStore = demoCollections.map((item) => ({ ...item }));
const customPreviewTrees = new Map<string, PreviewTreeNode[]>();
let draftId: string | null = null;
let draftBaseId: string | null = null;

function resolveCollectionTree(id: string): PreviewTreeNode[] {
  const custom = customPreviewTrees.get(id);
  if (custom) return custom;
  return getDemoCollectionPreview(id).tree_nodes.map((object) => {
    const disabled = id === 'demo-collection-photo' && object.id === 'demo-object-interface';
    const children = disabled
      ? []
      : object.children.flatMap((child) => {
          if (child.is_effectively_active) return [{ ...child, node_type: 'FlatModRoot' }];
          if (id !== 'demo-collection-photo') return [];
          return [{ ...child, node_type: 'FlatModRoot', is_enabled: true, status_kind: 'missing' }];
        });
    return {
      ...object,
      is_enabled: !disabled,
      is_effectively_active: !disabled,
      children,
      mod_count: children.length,
    };
  });
}

function preview(id: string): CollectionPreview {
  const collection = collectionsStore.find((item) => item.id === id);
  if (!collection) throw new Error(`Unknown demo collection: ${id}`);
  const tree = resolveCollectionTree(id);
  const state = projected(tree);
  return {
    collection: {
      ...collection,
      is_active: activeId === id && !partial,
      mod_count: state.summary.active_root_count,
    },
    tree_nodes: tree,
    projected_state: state,
  };
}

function projected(tree: PreviewTreeNode[]): ProjectedCollectionState {
  const roots = tree.flatMap((object) =>
    object.children.map((node) => ({
      object_id: object.id,
      root_key: node.id,
      display_name: node.name,
      root_type: 'FlatModRoot',
      source_path: node.path ?? node.name,
      thumbnail_hint: node.path,
      warnings: node.warnings,
      is_missing: node.status_kind === 'missing',
      is_safe: true,
      safety_source: 'manual',
    })),
  );
  return {
    object_states: tree.map((object) => ({
      object_id: object.id,
      display_name: object.name,
      path_key: object.path ?? object.id,
      is_enabled: object.is_enabled,
      active_root_count: object.children.length,
    })),
    active_roots: roots,
    summary: {
      object_count: tree.length,
      enabled_object_count: tree.filter((node) => node.is_enabled).length,
      active_root_count: roots.length,
      missing_root_count: roots.filter((root) => root.is_missing).length,
    },
  };
}

function runtime(): CollectionRuntimeSnapshot {
  const fallbackId = activeId ?? collectionsStore[0]?.id ?? 'demo-collection-story';
  const activeCollection = activeId
    ? (collectionsStore.find((item) => item.id === activeId) ?? null)
    : null;
  const tree = liveTree ?? resolveCollectionTree(fallbackId);
  return {
    game_id: 'demo-zenless',
    active_collection_id: activeCollection?.id ?? null,
    active_collection_name: activeCollection?.name ?? null,
    current_signature: activeCollection?.signature ?? '',
    is_dirty: partial || activeCollection === null,
    runtime_status: activeCollection ? (partial ? 'modified' : 'clean') : 'unsaved',
    is_safe: true,
    is_safety_classified: true,
    missing_count: activeCollection
      ? preview(activeCollection.id).projected_state.summary.missing_root_count
      : 0,
    last_changes: draftId
      ? {
          source: 'draft',
          collection_id: draftId,
          base_collection_id: draftBaseId,
          can_restore: true,
        }
      : null,
    current_mods: [],
    current_objects: [],
    current_tree_nodes: tree,
    projected_state: projected(tree),
  };
}

function descriptor(): CollectionRuntimeDescriptor {
  const state = runtime();
  return {
    game_id: state.game_id,
    active_collection_id: state.active_collection_id,
    active_collection_name: state.active_collection_name,
    runtime_status: state.runtime_status,
    missing_count: state.missing_count,
    last_changes: null,
    safety: { is_safe: true, is_safety_classified: true },
    counts: {
      active_mod_count: state.projected_state.summary.active_root_count,
      object_count: state.projected_state.summary.object_count,
      enabled_object_count: state.projected_state.summary.enabled_object_count,
    },
  };
}

function applyPreview(id: string): ApplyPreview {
  const target = preview(id);
  const current = runtime();
  return {
    collection_name: target.collection.name,
    current_state_name: current.active_collection_name,
    current_state_is_unsaved: current.is_dirty,
    current_tree_nodes: current.current_tree_nodes,
    target_tree_nodes: target.tree_nodes,
    effective_target_tree_nodes: target.tree_nodes,
    current_projected_state: current.projected_state,
    target_projected_state: target.projected_state,
    effective_target_projected_state: target.projected_state,
    safe_mode_enabled: false,
  };
}

function apply(id: string, ignoreMissing: boolean): ApplyResult {
  const target = preview(id);
  const currentKeys = new Set(runtime().projected_state.active_roots.map((root) => root.root_key));
  const missing = target.projected_state.active_roots
    .filter((root) => root.is_missing)
    .map((root) => root.source_path);
  if (missing.length > 0 && !ignoreMissing) {
    throw { type: 'MissingMods', payload: { count: missing.length, paths: missing } };
  }
  if (activeId && !draftId) {
    draftId = `demo-draft-${Date.now()}`;
    draftBaseId = activeId;
    customPreviewTrees.set(draftId, structuredClone(runtime().current_tree_nodes));
  }
  activeId = id;
  partial = missing.length > 0;
  liveTree = target.tree_nodes.map((object) => {
    const children = object.children.filter((node) => node.status_kind !== 'missing');
    return { ...object, children, mod_count: children.length };
  });
  const targetKeys = new Set(projected(liveTree).active_roots.map((root) => root.root_key));
  const enabled = [...targetKeys].filter((key) => !currentKeys.has(key)).length;
  const disabled = [...currentKeys].filter((key) => !targetKeys.has(key)).length;
  return {
    mods_enabled: enabled,
    mods_disabled: disabled,
    warnings: [],
    final_state_name: target.collection.name,
    partial_apply: partial,
    skipped_missing_paths: missing,
    runtime_path_rewrites: [],
    sync_warning: null,
  };
}

export function resolveDemoCollectionCommand(
  name: string,
  args: unknown[],
): DemoCommandResult | null {
  switch (name) {
    case 'listCollections':
      return handled(collectionsStore.map((collection) => preview(collection.id).collection));
    case 'getCollectionRuntimeState':
      return handled(runtime());
    case 'getCollectionRuntimeDescriptor':
      return handled(descriptor());
    case 'getCollectionPreview':
      return handled(preview(String(args[1] ?? args[0] ?? '')));
    case 'previewApplyCollection':
      return handled(applyPreview(String(args[1] ?? '')));
    case 'applyCollection': {
      try {
        return handled(apply(String(args[1] ?? ''), args[2] === true));
      } catch (error) {
        return handled(Promise.reject(error));
      }
    }
    case 'createCollection': {
      const collectionName = String(args[1] ?? '').trim() || 'Untitled Collection';
      const saveMode = String(args[2] ?? 'save_current_state');
      const sourceId = typeof args[3] === 'string' ? args[3] : null;
      const newId = `demo-collection-${collectionsStore.length + 1}`;
      const sourceTree =
        saveMode === 'clone_snapshot' && sourceId
          ? structuredClone(resolveCollectionTree(sourceId))
          : structuredClone(runtime().current_tree_nodes);
      customPreviewTrees.set(newId, sourceTree);
      const count = projected(sourceTree).summary.active_root_count;
      const summary = {
        id: newId,
        name: collectionName,
        is_safe: true,
        is_safety_classified: true,
        signature: `sig-${newId}`,
        is_active: saveMode !== 'clone_snapshot',
        updated_at: new Date().toISOString(),
        mod_count: count,
        is_locked: false,
      };
      collectionsStore = [...collectionsStore, summary];
      if (saveMode !== 'clone_snapshot') {
        activeId = newId;
        partial = false;
        draftId = null;
        draftBaseId = null;
      }
      return handled(summary);
    }
    case 'updateCollection': {
      const id = String(args[1] ?? '');
      const existing = collectionsStore.find((item) => item.id === id);
      if (existing?.is_locked) {
        return handled(
          Promise.reject(
            new Error(
              `Collection '${existing.name}' is locked; unlock it before editing or deleting`,
            ),
          ),
        );
      }
      const updatedName = typeof args[2] === 'string' ? args[2].trim() : null;
      const updatedSync = typeof args[3] === 'boolean' ? args[3] : null;
      const updatedSwapLock =
        args[4] === 'inherit' ||
        args[4] === 'lock_gameplay' ||
        args[4] === 'lock_all' ||
        args[4] === 'unlocked'
          ? args[4]
          : null;
      collectionsStore = collectionsStore.map((item) =>
        item.id === id
          ? {
              ...item,
              ...(updatedName ? { name: updatedName } : {}),
              ...(updatedSync !== null ? { sync_ini_preferences: updatedSync } : {}),
              ...(updatedSwapLock !== null ? { swaplock_mode: updatedSwapLock } : {}),
            }
          : item,
      );
      return handled(preview(id).collection);
    }
    case 'replaceCollectionWithCurrentState':
    case 'saveCollectionChanges': {
      const id = String(args[1] ?? '');
      const existing = collectionsStore.find((item) => item.id === id);
      if (existing?.is_locked) {
        return handled(
          Promise.reject(
            new Error(
              `Collection '${existing.name}' is locked; unlock it before editing or deleting`,
            ),
          ),
        );
      }
      customPreviewTrees.set(id, structuredClone(runtime().current_tree_nodes));
      activeId = id;
      partial = false;
      draftId = null;
      draftBaseId = null;
      return handled(preview(id).collection);
    }
    case 'restoreLastChanges': {
      const targetTree = draftId ? customPreviewTrees.get(draftId) : null;
      if (targetTree) {
        liveTree = structuredClone(targetTree);
      }
      activeId = draftBaseId;
      partial = false;
      draftId = null;
      draftBaseId = null;
      return handled(apply(activeId ?? collectionsStore[0]?.id ?? 'demo-collection-story', true));
    }
    case 'clearLastChanges': {
      draftId = null;
      draftBaseId = null;
      return handled(null);
    }
    case 'deleteCollection': {
      const id = String(args[1] ?? '');
      const existing = collectionsStore.find((item) => item.id === id);
      if (existing?.is_locked) {
        return handled(
          Promise.reject(
            new Error(
              `Collection '${existing.name}' is locked; unlock it before editing or deleting`,
            ),
          ),
        );
      }
      collectionsStore = collectionsStore.filter((item) => item.id !== id);
      if (activeId === id) {
        activeId = null;
      }
      return handled(null);
    }
    case 'setCollectionLocked': {
      const id = String(args[1] ?? '');
      const isLocked = Boolean(args[2]);
      collectionsStore = collectionsStore.map((item) =>
        item.id === id ? { ...item, is_locked: isLocked } : item,
      );
      return handled(preview(id).collection);
    }
    case 'replaceCollectionModMember': {
      const id = String(args[1] ?? '');
      const oldModPath = String(args[2] ?? '');
      const newModId = String(args[3] ?? '');
      const existing = collectionsStore.find((item) => item.id === id);
      if (existing?.is_locked) {
        return handled(
          Promise.reject(
            new Error(
              `Collection '${existing.name}' is locked; unlock it before editing or deleting`,
            ),
          ),
        );
      }
      const nextTree = structuredClone(resolveCollectionTree(id)).map((obj) => ({
        ...obj,
        children: obj.children.map((child) =>
          child.path === oldModPath || child.name === oldModPath
            ? { ...child, id: newModId, status_kind: 'enabled' as const }
            : child,
        ),
      }));
      customPreviewTrees.set(id, nextTree);
      return handled(preview(id).collection);
    }
    case 'getApplyProgress':
      return handled(null);
    case 'getReloadKey':
      return handled('F10');
    default:
      return null;
  }
}
