import { describe, expect, it } from 'vitest';
import type { PreviewTreeNode } from '@/entities/collection';
import { buildApplyPreviewDiff } from './applyPreviewDiff';

function makeModNode(id: string, objectId: string, isEffectivelyActive: boolean): PreviewTreeNode {
  return {
    id,
    name: id,
    kind: 'mod',
    path: `${objectId}/${id}`,
    object_id: objectId,
    mod_count: null,
    is_enabled: isEffectivelyActive,
    is_effectively_active: isEffectivelyActive,
    inactive_reason: null,
    show_inactive_chip: false,
    status_kind: isEffectivelyActive ? 'enabled' : 'disabled',
    node_type: 'FlatModRoot',
    collapse_children: false,
    warnings: [],
    children: [],
  };
}

function makeObjectNode(
  id: string,
  isEnabled: boolean,
  children: PreviewTreeNode[],
): PreviewTreeNode {
  return {
    id,
    name: id,
    kind: 'object',
    path: id,
    object_id: id,
    mod_count: children.length,
    is_enabled: isEnabled,
    is_effectively_active: isEnabled,
    inactive_reason: null,
    show_inactive_chip: false,
    status_kind: isEnabled ? 'enabled' : 'disabled',
    node_type: null,
    collapse_children: false,
    warnings: [],
    children,
  };
}

describe('buildApplyPreviewDiff regression guards', () => {
  it('marks mods under a newly enabled parent object as unchanged without double-counting enableCount', () => {
    const currentTree = [makeObjectNode('obj-1', false, [makeModNode('mod-1', 'obj-1', false)])];
    const targetTree = [makeObjectNode('obj-1', true, [makeModNode('mod-1', 'obj-1', true)])];

    const diff = buildApplyPreviewDiff({
      current_tree_nodes: currentTree,
      target_tree_nodes: targetTree,
      effective_target_tree_nodes: targetTree,
    });

    expect(diff.currentChanges.get('mod-1')).toBe('unchanged');
    expect(diff.targetChanges.get('mod-1')).toBe('unchanged');
    expect(diff.unchangedCount).toBe(1);
    expect(diff.enableCount).toBe(0);
    expect(diff.objectEnableCount).toBe(1);
  });
});
