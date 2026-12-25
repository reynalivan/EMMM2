import { useMemo, useState } from 'react';
import { AlertTriangle, ArrowLeft, FolderTree, RefreshCw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useActiveGame } from '@/entities/game';
import { useActiveConflicts, useIgnoredActiveModConflictGroupKeys } from '@/features/mod-runtime';
import {
  buildConflictModSetKey,
  ConflictGroupCard,
  ConflictModal,
  groupConflictsByModSet,
  type ConflictDecisions,
} from '@/features/conflict-report';
import { useAppStore } from '@/app/store';
import { openFolderConflictManagerDialog } from '@/features/workspace-runtime';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import {
  WorkspaceContextBar,
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import type { FolderNameConflictGroup } from '@/shared/api/tauri/bindings';

const EMPTY_GROUPS: FolderNameConflictGroup[] = [];
const EMPTY_DECISIONS: ConflictDecisions = new Map();
const EMPTY_PATH_ERRORS = new Map<string, string>();
const NOOP = () => undefined;
const NOOP_ASYNC = async () => undefined;
const getModGroupKey = (group: { key: string }) => group.key;
const getFolderGroupKey = (group: FolderNameConflictGroup) => group.group_id;

export default function ConflictReportPage() {
  const { t } = useTranslation(['dashboard', 'scanner', 'folder_grid', 'layout', 'settings']);
  const workspaceView = useAppStore((state) => state.workspaceView);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const { activeGame } = useActiveGame();
  const isFolderView = workspaceView === 'folder-conflicts';
  const [dialogOpen, setDialogOpen] = useState(false);

  const activeConflicts = useActiveConflicts();
  const ignoredGroupsQuery = useIgnoredActiveModConflictGroupKeys();
  const folderGroups = useAppStore((state) =>
    activeGame?.id
      ? (state.folderConflictReportsByGame[activeGame.id]?.groups ??
        state.folderConflictsByGame[activeGame.id] ??
        EMPTY_GROUPS)
      : EMPTY_GROUPS,
  );
  const ignoredGroupKeys = useMemo(
    () => new Set(ignoredGroupsQuery.data ?? []),
    [ignoredGroupsQuery.data],
  );
  const modGroups = useMemo(
    () => groupConflictsByModSet(activeConflicts.data ?? []),
    [activeConflicts.data],
  );

  const count = isFolderView ? folderGroups.length : (activeConflicts.data?.length ?? 0);
  const description = t(
    isFolderView
      ? 'conflict_pages.folder_page_description'
      : 'conflict_pages.hash_page_description',
    { count, game: activeGame?.name ?? '' },
  );

  return (
    <WorkspacePageFrame
      context={
        <WorkspaceContextBar
          description={description}
          actions={
            <button
              type="button"
              className="btn btn-ghost btn-sm min-h-9 gap-2"
              onClick={() => setWorkspaceView('diagnostics')}
            >
              <ArrowLeft size={15} aria-hidden="true" />
              {t('layout:nav.diagnostics')}
            </button>
          }
        />
      }
    >
      <WorkspacePageContent className="space-y-4">
        <header className="flex flex-wrap items-center justify-between gap-3">
          <p className="min-w-0 text-sm text-base-content/60">
            {t('conflict_pages.read_only_notice')}
          </p>
          {isFolderView ? (
            <button
              type="button"
              className="btn btn-primary btn-sm min-h-9 gap-2"
              onClick={() => openFolderConflictManagerDialog()}
              disabled={folderGroups.length === 0}
            >
              <FolderTree size={15} aria-hidden="true" />
              {t('folder_grid:conflict_manager.resolve_selected')}
            </button>
          ) : (
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-sm min-h-9 gap-2"
                onClick={() => void activeConflicts.refetch()}
                disabled={activeConflicts.isFetching}
              >
                <RefreshCw
                  size={15}
                  className={
                    activeConflicts.isFetching ? 'animate-spin motion-reduce:animate-none' : ''
                  }
                  aria-hidden="true"
                />
                {t('conflict_pages.refresh')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm min-h-9 gap-2"
                onClick={() => setDialogOpen(true)}
                disabled={modGroups.length === 0}
              >
                <AlertTriangle size={15} aria-hidden="true" />
                {t('conflict_pages.open_dialog')}
              </button>
            </div>
          )}
        </header>

        {!isFolderView && ignoredGroupsQuery.isError && (
          <div className="workspace-surface flex items-center justify-between gap-3 border border-warning/30 px-4 py-2.5 text-xs">
            <span className="text-warning">
              {t('conflict_pages.ignored_load_failed', {
                defaultValue: 'Could not load ignored conflict groups.',
              })}
            </span>
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              onClick={() => void ignoredGroupsQuery.refetch()}
            >
              {t('conflict_pages.retry')}
            </button>
          </div>
        )}

        {isFolderView ? (
          <FolderConflictList groups={folderGroups} onResolve={openFolderConflictManagerDialog} />
        ) : activeConflicts.isLoading ? (
          <div role="status" aria-busy="true">
            <WorkspacePanelSkeleton variant="inbox" />
            <span className="sr-only">{t('conflict_pages.loading')}</span>
          </div>
        ) : activeConflicts.isError ? (
          <div className="workspace-surface flex items-center justify-between gap-3 p-5">
            <p className="text-sm text-error">{t('conflict_pages.load_failed')}</p>
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => void activeConflicts.refetch()}
            >
              {t('conflict_pages.retry')}
            </button>
          </div>
        ) : modGroups.length === 0 ? (
          <div className="workspace-surface p-8 text-center text-sm text-base-content/60">
            {t('scanner:conflict_modal.empty')}
          </div>
        ) : (
          <VirtualList
            items={modGroups}
            getItemKey={getModGroupKey}
            estimateSize={(group) => 120 + group.conflicts.length * 64}
            ariaLabel={t('conflict_pages.active_title')}
            className="max-h-[calc(100vh-14rem)] pr-1"
            contentClassName="space-y-3"
            renderItem={(group) => (
              <article className="workspace-surface mb-3 p-4">
                <ConflictGroupCard
                  gameId={activeGame?.id ?? ''}
                  modsRoot={activeGame?.mod_path ?? null}
                  conflictSet={group}
                  decisions={EMPTY_DECISIONS}
                  pathErrors={EMPTY_PATH_ERRORS}
                  disabled={false}
                  readOnly
                  ignored={group.conflicts.every((conflict) =>
                    ignoredGroupKeys.has(buildConflictModSetKey(conflict.mod_paths)),
                  )}
                  applied={false}
                  onKeep={NOOP}
                  onDisable={NOOP}
                  onOpenFolder={NOOP_ASYNC}
                  onIgnoreGroup={NOOP}
                  onRestoreGroup={NOOP}
                />
              </article>
            )}
          />
        )}
      </WorkspacePageContent>

      {!isFolderView && activeGame && (
        <ConflictModal
          open={dialogOpen}
          onClose={() => setDialogOpen(false)}
          conflicts={activeConflicts.data ?? []}
          gameId={activeGame.id}
          refreshConflicts={async () => {
            const result = await activeConflicts.refetch();
            if (result.error) throw result.error;
            return result.data ?? [];
          }}
          ignoredGroupKeys={ignoredGroupKeys}
          isIgnoredGroupsLoading={ignoredGroupsQuery.isLoading}
          ignoredGroupsError={ignoredGroupsQuery.error}
          onRetryIgnoredGroups={() => void ignoredGroupsQuery.refetch()}
        />
      )}
    </WorkspacePageFrame>
  );
}

function FolderConflictList({
  groups,
  onResolve,
}: {
  groups: FolderNameConflictGroup[];
  onResolve: (groupId?: string) => void;
}) {
  const { t } = useTranslation(['dashboard', 'folder_grid']);

  if (groups.length === 0) {
    return (
      <div className="workspace-surface p-8 text-center text-sm text-base-content/60">
        {t('conflict_pages.empty_folder')}
      </div>
    );
  }

  return (
    <VirtualList
      items={groups}
      getItemKey={getFolderGroupKey}
      estimateSize={(group) => 116 + group.candidates.length * 40}
      ariaLabel={t('conflict_pages.folder_title')}
      className="max-h-[calc(100vh-14rem)] pr-1"
      contentClassName="space-y-3"
      renderItem={(group) => (
        <article className="workspace-surface mb-3 flex flex-col gap-3 p-4 sm:flex-row sm:items-start sm:justify-between">
          <div className="min-w-0 space-y-2">
            <h2 className="truncate font-semibold">{group.display_name}</h2>
            <p className="text-xs text-base-content/55">
              {t('conflict_pages.folder_candidate_count', { count: group.candidates.length })}
            </p>
            <ul className="space-y-1 text-xs text-base-content/65">
              {group.candidates.slice(0, 4).map((candidate) => (
                <li
                  key={candidate.path}
                  className="truncate font-mono"
                  title={formatWindowsPath(candidate.path)}
                >
                  {formatWindowsPath(candidate.path)}
                </li>
              ))}
            </ul>
          </div>
          <button
            type="button"
            className="btn btn-outline btn-sm shrink-0"
            onClick={() => onResolve(group.group_id)}
          >
            {t('folder_grid:conflict_manager.resolve_selected')}
          </button>
        </article>
      )}
    />
  );
}
