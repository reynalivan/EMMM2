import { useMemo, useRef } from 'react';
import { ChevronRight, LoaderCircle, Pencil, RefreshCw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceExplorerNode, WorkspaceNode } from '@/entities/workspace';
import { isWorkspaceExplorerNode } from '@/entities/workspace';
import type { useSharedModActions } from '@/features/mod-runtime';
import { buildWorkspaceSwitchPolicy } from '@/features/workspace-runtime';
import { maskWorkspaceNodeCapabilities } from '@/features/workspace-runtime';
import { WorkspaceSwitchControl } from '@/features/workspace-runtime';
import PreviewPanelContextMenu from './PreviewPanelContextMenu';

type PreviewActions = ReturnType<typeof useSharedModActions>;

interface PreviewHeaderProps {
  selectedFolder: WorkspaceExplorerNode | null | undefined;
  resolvedTitle: string | null;
  resolvedSubtitle: string | null;
  titleDraft: string;
  warningText: string | null;
  warningTooltip: string | null;
  sourceUnavailableMessage: string | null;
  hasKnownUpdateSource?: boolean;
  hasAvailableUpdate?: boolean;
  isCheckingUpdate?: boolean;
  onCheckUpdate?: () => void;
  canEdit: boolean;
  actions: PreviewActions;
  onTitleChange: (value: string) => void;
  onBackToGrid: () => void;
  onClearSelection: () => void;
}

export default function PreviewHeader({
  selectedFolder,
  resolvedTitle,
  resolvedSubtitle,
  titleDraft,
  warningText,
  warningTooltip,
  sourceUnavailableMessage,
  hasKnownUpdateSource = false,
  hasAvailableUpdate = false,
  isCheckingUpdate = false,
  onCheckUpdate,
  canEdit,
  actions,
  onTitleChange,
  onBackToGrid,
  onClearSelection,
}: PreviewHeaderProps) {
  const { t } = useTranslation(['preview', 'common']);
  const titleInputRef = useRef<HTMLInputElement>(null);
  const actionFolder = useMemo(
    () => (selectedFolder ? maskWorkspaceNodeCapabilities(selectedFolder, !canEdit) : null),
    [canEdit, selectedFolder],
  );
  const switchPolicy = buildWorkspaceSwitchPolicy(t, actionFolder);
  const pendingDesiredEnabled = actions.getPendingDesiredEnabled(actionFolder);
  const displayedSwitchPolicy =
    pendingDesiredEnabled === undefined
      ? switchPolicy
      : {
          ...switchPolicy,
          checked: pendingDesiredEnabled,
          label: switchPolicy.blocked
            ? switchPolicy.label
            : t(pendingDesiredEnabled ? 'common:status.enabled' : 'common:status.disabled'),
        };

  const visibleSubtitle = (() => {
    if (!resolvedSubtitle) return null;
    const parts = resolvedSubtitle
      .split(/\s*[•·]\s*/)
      .map((part) => part.trim())
      .filter((part) => part.length > 0 && part.toLowerCase() !== 'unknown');
    if (parts.length === 0) return null;
    if (parts.length === 1 && /^v?1\.0(\.0)?$/i.test(parts[0])) return null;
    return parts.join(' • ');
  })();

  return (
    <div className="sticky top-[var(--workspace-topbar-height)] z-20 -mx-4 mb-3 block border-b border-base-content/10 bg-base-100/95 py-2.5">
      {/* Row 1: Back (mobile) + Inline Switch + Editable Title + Update dot (known source only) + Menu + Close */}
      <div className="flex items-center justify-between gap-2 px-4">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <button
            onClick={onBackToGrid}
            aria-label={t('preview:actions.back_to_grid')}
            className="btn btn-circle btn-ghost btn-sm shrink-0 text-base-content/55 hover:text-base-content md:hidden"
          >
            <ChevronRight className="rotate-180" size={16} />
          </button>
          <WorkspaceSwitchControl
            node={actionFolder}
            policy={displayedSwitchPolicy}
            isPending={!canEdit || actions.isSwitchPending}
            isBusy={
              isWorkspaceExplorerNode(actionFolder) && actions.isFolderSwitchPending(actionFolder)
            }
            size="xs"
            ariaLabel={t('preview:actions.toggle_enabled')}
            onToggle={(node: WorkspaceNode) => {
              if (isWorkspaceExplorerNode(node)) {
                void actions.handleToggleEnabled(node);
              }
            }}
          />
          <div className="group/title relative flex min-w-0 flex-1 items-center">
            <input
              ref={titleInputRef}
              type="text"
              aria-label={t('preview:actions.rename_mod')}
              title={canEdit ? t('preview:actions.rename_mod') : undefined}
              className={`min-w-0 flex-1 rounded bg-transparent px-1 py-0.5 text-base font-semibold text-base-content outline-none transition-colors duration-150 hover:bg-base-content/5 focus:bg-base-200/50 focus:ring-1 focus:ring-primary ${
                canEdit ? 'pr-6' : ''
              }`}
              value={titleDraft || ''}
              placeholder={resolvedTitle || t('preview:empty.no_mod_selected')}
              onChange={(event) => onTitleChange(event.target.value)}
              disabled={!canEdit}
            />
            {canEdit && (
              <Pencil
                size={12}
                aria-hidden="true"
                className="pointer-events-none absolute right-1.5 text-base-content/40 opacity-0 transition-opacity group-hover/title:opacity-100 group-focus-within/title:opacity-0"
              />
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-0.5">
          {hasKnownUpdateSource && onCheckUpdate && (
            <button
              type="button"
              className="btn btn-circle btn-ghost btn-sm relative text-base-content/60 hover:text-base-content"
              onClick={onCheckUpdate}
              disabled={isCheckingUpdate}
              aria-label={t('preview:mod_updates.check')}
              title={
                hasAvailableUpdate
                  ? t('preview:mod_updates.available', 'Update available')
                  : t('preview:mod_updates.check')
              }
            >
              {isCheckingUpdate ? (
                <LoaderCircle size={14} className="animate-spin" aria-hidden="true" />
              ) : (
                <RefreshCw size={14} aria-hidden="true" />
              )}
              {hasAvailableUpdate && (
                <span
                  aria-hidden="true"
                  className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-primary"
                />
              )}
            </button>
          )}
          {actionFolder && (
            <PreviewPanelContextMenu
              folder={actionFolder}
              onRename={() => canEdit && actions.handleRenameRequest(actionFolder)}
              onDelete={() => canEdit && actions.handleDeleteRequest(actionFolder)}
              onToggle={(folder) => canEdit && actions.handleToggleEnabled(folder)}
              onToggleFavorite={(folder) => canEdit && actions.handleToggleFavorite(folder)}
              onEnableOnlyThis={(folder) => canEdit && actions.handleEnableOnlyThis(folder)}
              onOpenMoveDialog={canEdit ? actions.openMoveDialog : undefined}
              onToggleSafe={(folder) => canEdit && actions.handleToggleSafeRequest(folder)}
            />
          )}
          <button
            onClick={onClearSelection}
            aria-label={t('preview:actions.unselect_mod')}
            className="btn btn-circle btn-ghost btn-sm hidden text-base-content/40 hover:bg-base-content/5 hover:text-base-content md:inline-flex"
            title={t('preview:actions.close')}
          >
            <X size={18} />
          </button>
        </div>
      </div>

      {/* Row 2: Meaningful subtitle / warning only */}
      {(visibleSubtitle || sourceUnavailableMessage || warningText) && (
        <div className="mt-1 flex min-w-0 items-center gap-1.5 px-4 text-xs text-base-content/60">
          {visibleSubtitle && (
            <span className="truncate" title={visibleSubtitle}>
              {visibleSubtitle}
            </span>
          )}
          {(sourceUnavailableMessage || warningText) && (
            <span
              className="truncate text-warning"
              title={sourceUnavailableMessage ?? warningTooltip ?? warningText ?? undefined}
            >
              {sourceUnavailableMessage ?? warningText}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
