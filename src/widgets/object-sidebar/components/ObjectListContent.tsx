/**
 * ObjectListContent — virtualized list rendering for Object mode.
 * Includes sticky selected-item indicator with solid bg. Extracted from ObjectList (350-line limit).
 */

import { type Ref } from 'react';
import { type Virtualizer } from '@tanstack/react-virtual';
import { ChevronUp, ChevronDown } from 'lucide-react';
import { useActiveGame } from '@/entities/game';
import ObjectRowItem from './ObjectRowItem';
import CategorySection from './CategorySection';
import { ObjectContextMenu, type ContextMenuTarget } from './ObjectContextMenu';
import { buildObjectContextMenuTarget } from './ObjectContextMenuTarget';
import { ContextMenu } from '../../../shared/ui/components/ui/ContextMenu';
import type { FlatItem } from '../hooks/useObjectListVirtualizer';
import {
  buildWorkspaceObjectActionPolicy,
  maskWorkspaceNodeCapabilities,
  normalizeWorkspacePath,
} from '@/features/workspace-runtime';
import type { WorkspaceObjectNode } from '@/entities/workspace';

function contextTarget(
  node: WorkspaceObjectNode,
  mutationsDisabled: boolean,
  switchDisabled: boolean,
): ContextMenuTarget {
  const maskedNode = maskWorkspaceNodeCapabilities(node, mutationsDisabled);
  const masked = buildObjectContextMenuTarget(maskedNode);
  const maskedPolicy = buildWorkspaceObjectActionPolicy(maskedNode);
  const switchPolicy = buildWorkspaceObjectActionPolicy(node);
  return {
    ...masked,
    actionPolicy: {
      ...maskedPolicy,
      canEnable: !switchDisabled && switchPolicy.canEnable,
      canDisable: !switchDisabled && switchPolicy.canDisable,
    },
  };
}

interface ContentProps {
  parentRef: Ref<HTMLDivElement>;
  rowVirtualizer: Virtualizer<HTMLDivElement, Element>;
  flatObjectItems: FlatItem[];
  selectedObjectFolderPath: string | null;
  selectedObjectType: string | null;
  onSelectObject: (folderPath: string) => void;
  setSelectedObjectType: (type: string | null) => void;
  isMobile: boolean;
  /* Sticky */
  stickyPosition: 'top' | 'bottom' | null;
  selectedIndex: number;
  scrollToSelected: () => void;
  /* Context menu deps */
  contextMenuProps: ContextMenuHandlerProps;
  /* DnD per-item highlight */
  isDragging?: boolean;
  hoveredItemId?: string | null;
  /* Bulk select */
  isBulkSelected?: (id: string) => boolean;
  onToggleBulkSelect?: (id: string, ctrl: boolean, shift: boolean) => void;
  mutationsDisabled?: boolean;
  switchDisabled?: boolean;
  isObjectSwitchPending?: (node: import('@/entities/workspace').WorkspaceObjectNode) => boolean;
  getObjectPendingDesiredEnabled?: (node: WorkspaceObjectNode) => boolean | undefined;
  conflictingObjectPaths?: ReadonlySet<string>;
}

/** Shared props for building ObjectContextMenu */
export interface ContextMenuHandlerProps {
  activeGameId?: string | null;
  objectTools?: ReadonlyArray<{ id: string; name: string }>;
  isSyncing: boolean;
  categoryNames: { name: string; label?: string }[];
  handleEdit: (id: string) => void;
  handleSyncWithDb: (id: string, name: string) => void;
  handleDeleteObject: (id: string) => void;
  handlePin: (id: string) => void;
  handleMoveCategory: (id: string, category: string, type: 'object') => void;
  handleRevealInExplorer?: (id: string) => void;
  handleEnableObject?: (id: string) => void;
  handleDisableObject?: (id: string) => void;
  handleDisableObjectMods?: (id: string) => void;
}

/** Build the context menu content for an item */
function renderContextMenu(item: ContextMenuTarget, ctx: ContextMenuHandlerProps) {
  return (
    <ObjectContextMenu
      item={item}
      activeGameId={ctx.activeGameId}
      objectTools={ctx.objectTools}
      isSyncing={ctx.isSyncing}
      categories={ctx.categoryNames}
      onEditObject={ctx.handleEdit}
      onSyncWithDb={ctx.handleSyncWithDb}
      onDeleteObject={ctx.handleDeleteObject}
      onPin={ctx.handlePin}
      onMoveCategory={ctx.handleMoveCategory}
      onRevealInExplorer={ctx.handleRevealInExplorer}
      onEnableObject={ctx.handleEnableObject}
      onDisableObject={ctx.handleDisableObject}
      onDisableObjectMods={ctx.handleDisableObjectMods}
    />
  );
}

export default function ObjectListContent({
  parentRef,
  rowVirtualizer,
  flatObjectItems,
  selectedObjectFolderPath,
  selectedObjectType,
  onSelectObject,
  setSelectedObjectType,
  isMobile,
  stickyPosition,
  selectedIndex,
  scrollToSelected,
  contextMenuProps,
  isDragging,
  hoveredItemId,
  isBulkSelected,
  onToggleBulkSelect,
  mutationsDisabled = false,
  switchDisabled = false,
  isObjectSwitchPending,
  getObjectPendingDesiredEnabled,
  conflictingObjectPaths,
}: ContentProps) {
  const { activeGame } = useActiveGame();
  const ctx = contextMenuProps;

  return (
    <div className="flex-1 relative min-h-0">
      {/* Scroll container */}
      <div
        ref={parentRef}
        className="absolute inset-0 overflow-y-auto custom-scrollbar px-2 py-1.5"
      >
        <div className="relative w-full" style={{ height: `${rowVirtualizer.getTotalSize()}px` }}>
          {rowVirtualizer.getVirtualItems().map((virtualItem) => {
            const item = flatObjectItems[virtualItem.index];
            if (!item) return null;

            if (item.type === 'header') {
              return (
                <div
                  key={`cat-${item.category.name}`}
                  className="absolute top-0 left-0 w-full"
                  style={{
                    height: `${virtualItem.size}px`,
                    transform: `translateY(${virtualItem.start}px)`,
                  }}
                >
                  <CategorySection
                    category={item.category}
                    count={item.count}
                    isSelected={selectedObjectType === item.category.name}
                    onSelect={() =>
                      setSelectedObjectType(
                        selectedObjectType === item.category.name ? null : item.category.name,
                      )
                    }
                  />
                </div>
              );
            }

            if (item.type === 'sub-header') {
              return (
                <div
                  key={`sub-${item.parentCategory}-${item.label}`}
                  className="absolute top-0 left-0 w-full pl-4"
                  style={{
                    height: `${virtualItem.size}px`,
                    transform: `translateY(${virtualItem.start}px)`,
                  }}
                >
                  <div className="flex items-center gap-2 px-2 py-1 text-base-content/60">
                    <span className="text-xs font-medium">{item.label}</span>
                    <span className="text-xs tabular-nums text-base-content/45">{item.count}</span>
                  </div>
                </div>
              );
            }

            return (
              <div
                key={item.obj.id}
                className="absolute top-0 left-0 w-full"
                style={{
                  height: `${virtualItem.size}px`,
                  transform: `translateY(${virtualItem.start}px)`,
                }}
              >
                <ContextMenu
                  content={() =>
                    renderContextMenu(
                      contextTarget(item.obj, mutationsDisabled, switchDisabled),
                      ctx,
                    )
                  }
                >
                  <ObjectRowItem
                    obj={item.obj}
                    isSelected={
                      selectedObjectFolderPath === item.obj.folder_path &&
                      selectedObjectFolderPath !== null
                    }
                    isMobile={isMobile}
                    onClick={() => onSelectObject(item.obj.folder_path)}
                    isDropTarget={isDragging && hoveredItemId === item.obj.id}
                    isBulkSelected={isBulkSelected?.(item.obj.id)}
                    onToggleBulkSelect={item.obj.is_registered ? onToggleBulkSelect : undefined}
                    isSwitchPending={isObjectSwitchPending?.(item.obj)}
                    pendingDesiredEnabled={getObjectPendingDesiredEnabled?.(item.obj)}
                    hasHashConflict={Boolean(
                      conflictingObjectPaths?.has(
                        normalizeWorkspacePath(item.obj.folder_path).toLocaleLowerCase(),
                      ),
                    )}
                    activeGameId={activeGame?.id}
                    activeGameModPath={activeGame?.mod_path}
                  />
                </ContextMenu>
              </div>
            );
          })}
        </div>
      </div>

      {/* Sticky selected-item indicator */}
      <StickyRow
        stickyPosition={stickyPosition}
        selectedIndex={selectedIndex}
        scrollToSelected={scrollToSelected}
        flatObjectItems={flatObjectItems}
        isMobile={isMobile}
        contextMenuProps={ctx}
        mutationsDisabled={mutationsDisabled}
        switchDisabled={switchDisabled}
        conflictingObjectPaths={conflictingObjectPaths}
      />
    </div>
  );
}

/* ── Sticky Row — solid bg, border, shadow, direction indicator ── */

interface StickyRowProps {
  stickyPosition: 'top' | 'bottom' | null;
  selectedIndex: number;
  scrollToSelected: () => void;
  flatObjectItems: FlatItem[];
  isMobile: boolean;
  contextMenuProps: ContextMenuHandlerProps;
  mutationsDisabled: boolean;
  switchDisabled: boolean;
  conflictingObjectPaths?: ReadonlySet<string>;
}

function StickyRow({
  stickyPosition,
  selectedIndex,
  scrollToSelected,
  flatObjectItems,
  isMobile,
  contextMenuProps: ctx,
  mutationsDisabled,
  switchDisabled,
  conflictingObjectPaths,
}: StickyRowProps) {
  if (!stickyPosition || selectedIndex < 0) return null;

  const isTop = stickyPosition === 'top';
  const DirectionIcon = isTop ? ChevronUp : ChevronDown;

  const item = flatObjectItems[selectedIndex];
  if (!item || item.type !== 'row') return null;

  return (
    <div
      className={`absolute left-0 right-0 z-10 px-2 cursor-pointer ${
        isTop
          ? '-top-1 pt-1 border-b border-base-300/30'
          : '-bottom-1 pb-1 border-t border-base-300/30 shadow-[0_-4px_12px_var(--color-border-muted)]'
      }`}
      onClick={scrollToSelected}
    >
      <div className="bg-base-100/95 backdrop-blur-md rounded-lg relative">
        <ContextMenu
          content={renderContextMenu(
            contextTarget(item.obj, mutationsDisabled, switchDisabled),
            ctx,
          )}
        >
          <ObjectRowItem
            obj={item.obj}
            isSelected
            isMobile={isMobile}
            onClick={scrollToSelected}
            hasHashConflict={Boolean(
              conflictingObjectPaths?.has(
                normalizeWorkspacePath(item.obj.folder_path).toLocaleLowerCase(),
              ),
            )}
          />
        </ContextMenu>
        {/* Direction indicator */}
        <div className="absolute right-3 top-1/2 -translate-y-1/2">
          <DirectionIcon size={14} className="text-primary/60" />
        </div>
      </div>
    </div>
  );
}
