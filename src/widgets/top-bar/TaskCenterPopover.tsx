import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { useQuery } from '@tanstack/react-query';
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Download,
  LoaderCircle,
  RotateCcw,
  Sparkles,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useTaskCenterStore, type TaskCenterItem } from '@/shared/model/taskCenterStore';
import { useAppUpdaterStore } from '@/shared/model/appUpdaterStore';
import { LiquidSurface } from '@/shared/ui/liquid';
import { toast } from '@/shared/ui/toast';
import { useBackgroundIndexingStatus } from '@/features/workspace-runtime';
import {
  downloadsQueryKey,
  getDownloadSpeedBps,
  type BrowserDownloadItem,
} from '@/entities/browser';

type CenterTab = 'all' | 'downloads' | 'tasks';

const POPOVER_WIDTH_PX = 368;
const POPOVER_GAP_PX = 8;

function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return '';
  return `${formatBytes(bps)}/s`;
}

function isDownloadActive(item: BrowserDownloadItem): boolean {
  return item.status === 'in_progress' || item.status === 'requested';
}

function formatDownloadStatus(status: BrowserDownloadItem['status']): string {
  if (status === 'in_progress') return 'Downloading';
  if (status === 'requested') return 'Starting';
  if (status === 'paused') return 'Paused';
  if (status === 'finished' || status === 'imported') return 'Done';
  if (status === 'failed') return 'Failed';
  return 'Cancelled';
}

function downloadBadgeClass(status: BrowserDownloadItem['status']): string {
  if (status === 'in_progress' || status === 'requested') return 'badge-primary';
  if (status === 'finished' || status === 'imported') return 'badge-success';
  if (status === 'failed') return 'badge-error';
  return 'badge-ghost';
}

function taskStatusIcon(status: TaskCenterItem['status']) {
  if (status === 'running') {
    return (
      <LoaderCircle size={14} className="shrink-0 animate-spin text-primary" aria-hidden="true" />
    );
  }
  if (status === 'done') {
    return <CheckCircle2 size={14} className="shrink-0 text-success" aria-hidden="true" />;
  }
  if (status === 'error') {
    return <AlertTriangle size={14} className="shrink-0 text-error" aria-hidden="true" />;
  }
  return <XCircle size={14} className="shrink-0 text-warning" aria-hidden="true" />;
}

export interface TaskCenterPopoverProps {
  open: boolean;
  gameId: string | null;
  anchorRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onOpenDownloads: () => void;
  onOpenUpdates: () => void;
}

export function TaskCenterPopover({
  open,
  gameId,
  anchorRef,
  onClose,
  onOpenDownloads,
  onOpenUpdates,
}: TaskCenterPopoverProps) {
  const { t } = useTranslation(['layout', 'common']);
  const overlayRef = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const [tab, setTab] = useState<CenterTab>('all');

  const tasks = useTaskCenterStore((state) => state.tasks);
  const removeTask = useTaskCenterStore((state) => state.removeTask);
  const clearFinishedTasks = useTaskCenterStore((state) => state.clearFinished);
  const availableUpdate = useAppUpdaterStore((state) => state.update);
  const backgroundIndexing = useBackgroundIndexingStatus();

  const downloadsQuery = useQuery({
    queryKey: downloadsQueryKey(gameId),
    queryFn: async () => (await commands.browserListDownloads(gameId!)) as BrowserDownloadItem[],
    enabled: Boolean(open && gameId),
    refetchInterval: open ? 1500 : false,
  });

  const downloads = useMemo(() => downloadsQuery.data ?? [], [downloadsQuery.data]);
  const activeDownloads = useMemo(() => downloads.filter(isDownloadActive), [downloads]);
  const recentDownloads = useMemo(() => downloads.slice(0, 8), [downloads]);

  const indexingTasks = useMemo<TaskCenterItem[]>(() => {
    const items: TaskCenterItem[] = [];
    for (const session of backgroundIndexing.sessions) {
      const hasPending = session.games.some((g) => g.phase !== 'Ready');
      if (!hasPending) continue;
      const needsAttention = session.games.some(
        (g) => g.phase === 'NeedsAttention' || g.phase === 'Failed',
      );
      items.push({
        id: `indexing:${session.session_id}`,
        kind: 'scan',
        label: t('layout:game_selector.indexing.background', {
          completed: session.completed_games,
          total: session.total_games,
        }),
        status: needsAttention ? 'error' : 'running',
        progressCurrent: session.completed_games,
        progressTotal: session.total_games,
        updatedAt: 0,
      });
    }
    return items;
  }, [backgroundIndexing.sessions, t]);

  const allTasks = useMemo(() => [...indexingTasks, ...tasks], [indexingTasks, tasks]);
  const runningTasksCount = useMemo(
    () => allTasks.filter((item) => item.status === 'running').length,
    [allTasks],
  );
  const finishedTasksCount = useMemo(
    () => tasks.filter((item) => item.status !== 'running').length,
    [tasks],
  );

  useLayoutEffect(() => {
    if (!open) {
      setPosition(null);
      return;
    }
    const updatePosition = () => {
      const btn = anchorRef.current;
      if (!btn) return;
      const rect = btn.getBoundingClientRect();
      const width = Math.min(POPOVER_WIDTH_PX, window.innerWidth - POPOVER_GAP_PX * 2);
      const preferredLeft = rect.right - width;
      const maxLeft = Math.max(POPOVER_GAP_PX, window.innerWidth - width - POPOVER_GAP_PX);
      setPosition({
        left: Math.min(Math.max(preferredLeft, POPOVER_GAP_PX), maxLeft),
        top: rect.bottom + POPOVER_GAP_PX,
      });
    };
    updatePosition();
    window.addEventListener('resize', updatePosition);
    return () => window.removeEventListener('resize', updatePosition);
  }, [open, anchorRef]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (!overlayRef.current?.contains(target) && !anchorRef.current?.contains(target)) {
        onClose();
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        onClose();
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [open, anchorRef, onClose]);

  const handleCancelDownload = async (id: string) => {
    try {
      await commands.browserCancelDownload(id, false);
      void downloadsQuery.refetch();
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleRetryDownload = async (id: string) => {
    try {
      await commands.browserRetryDownload(id);
      void downloadsQuery.refetch();
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  if (!open || !position || typeof document === 'undefined') {
    return null;
  }

  const showDownloads = tab === 'all' || tab === 'downloads';
  const showTasks = tab === 'all' || tab === 'tasks';
  const hasAny =
    (showDownloads && recentDownloads.length > 0) ||
    (showTasks && (allTasks.length > 0 || Boolean(availableUpdate)));

  return createPortal(
    <div
      ref={overlayRef}
      data-testid="task-center-popover"
      style={{
        position: 'fixed',
        left: position.left,
        top: position.top,
        width: Math.min(POPOVER_WIDTH_PX, window.innerWidth - POPOVER_GAP_PX * 2),
        zIndex: 'calc(var(--workspace-layer-topbar) + 30)',
      }}
      role="dialog"
      aria-label={t('layout:task_center.title', 'Tasks & Downloads')}
    >
      <LiquidSurface
        liquidRole="overlay"
        className="overflow-hidden rounded-xl border border-base-content/15 shadow-2xl"
        contentClassName="flex max-h-[min(520px,75vh)] flex-col"
      >
        <div className="flex items-center justify-between gap-2 border-b border-base-content/10 px-3 py-2.5">
          <div className="flex items-center gap-2">
            <Activity size={15} className="text-primary" aria-hidden="true" />
            <span className="text-xs font-semibold text-base-content">
              {t('layout:task_center.title', 'Activity')}
            </span>
            {runningTasksCount + activeDownloads.length > 0 && (
              <span className="badge badge-primary badge-xs">
                {runningTasksCount + activeDownloads.length}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1">
            {finishedTasksCount > 0 && (
              <button
                type="button"
                className="btn btn-ghost btn-xs h-6 min-h-0 px-1.5 text-[11px] text-base-content/65"
                onClick={clearFinishedTasks}
                title={t('layout:task_center.clear_finished', 'Clear finished tasks')}
              >
                <Trash2 size={12} aria-hidden="true" />
              </button>
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square h-6 min-h-0 w-6 text-base-content/60"
              onClick={onClose}
              aria-label={t('common:actions.close', 'Close')}
            >
              <X size={13} aria-hidden="true" />
            </button>
          </div>
        </div>

        <div className="flex items-center gap-1 border-b border-base-content/10 px-3 py-1.5">
          {(
            [
              { id: 'all', label: t('layout:task_center.tab_all', 'All') },
              {
                id: 'downloads',
                label: `${t('layout:task_center.tab_downloads', 'Downloads')} (${recentDownloads.length})`,
              },
              {
                id: 'tasks',
                label: `${t('layout:task_center.tab_tasks', 'Tasks')} (${allTasks.length})`,
              },
            ] as const
          ).map((entry) => (
            <button
              key={entry.id}
              type="button"
              className={`rounded-md px-2 py-1 text-[11px] font-medium transition-colors ${
                tab === entry.id
                  ? 'bg-primary/15 text-primary'
                  : 'text-base-content/65 hover:bg-base-content/8 hover:text-base-content'
              }`}
              onClick={() => setTab(entry.id)}
            >
              {entry.label}
            </button>
          ))}
        </div>

        <div className="flex-1 space-y-2 overflow-y-auto p-3">
          {showTasks && availableUpdate && (
            <button
              type="button"
              onClick={() => {
                onClose();
                onOpenUpdates();
              }}
              className="flex w-full items-center justify-between gap-2 rounded-lg border border-primary/25 bg-primary/8 px-2.5 py-2 text-left transition-colors hover:bg-primary/12"
            >
              <div className="flex min-w-0 items-center gap-2">
                <Sparkles size={14} className="shrink-0 text-primary" aria-hidden="true" />
                <div className="min-w-0">
                  <p className="truncate text-xs font-medium text-base-content">
                    {t('layout:task_center.update_available', {
                      version: availableUpdate.version,
                      defaultValue: `Update v${availableUpdate.version} available`,
                    })}
                  </p>
                </div>
              </div>
              <ArrowRight size={13} className="shrink-0 text-primary" aria-hidden="true" />
            </button>
          )}

          {showTasks && allTasks.length > 0 && (
            <div className="space-y-1.5">
              {tab === 'all' && (
                <p className="px-0.5 text-[10px] font-semibold uppercase tracking-wide text-base-content/45">
                  {t('layout:task_center.tab_tasks', 'Tasks')}
                </p>
              )}
              {allTasks.map((task) => {
                const hasPct =
                  typeof task.progressTotal === 'number' &&
                  task.progressTotal > 0 &&
                  typeof task.progressCurrent === 'number';
                const pct = hasPct
                  ? Math.min(100, Math.round((task.progressCurrent! / task.progressTotal!) * 100))
                  : null;
                const isRemovable = !task.id.startsWith('indexing:') && task.status !== 'running';

                return (
                  <div
                    key={task.id}
                    className="space-y-1 rounded-lg border border-base-content/10 bg-base-200/40 px-2.5 py-2"
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        {taskStatusIcon(task.status)}
                        <span className="truncate text-xs font-medium text-base-content">
                          {task.label}
                        </span>
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        {task.status === 'running' && task.cancellable && task.onCancel && (
                          <button
                            type="button"
                            className="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 text-base-content/60"
                            onClick={task.onCancel}
                            title={t('common:actions.cancel', 'Cancel')}
                          >
                            <X size={11} aria-hidden="true" />
                          </button>
                        )}
                        {isRemovable && (
                          <button
                            type="button"
                            className="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 text-base-content/50"
                            onClick={() => removeTask(task.id)}
                            title={t('common:actions.remove', 'Remove')}
                          >
                            <Trash2 size={11} aria-hidden="true" />
                          </button>
                        )}
                      </div>
                    </div>
                    {(task.detail || pct !== null) && (
                      <div className="flex items-center justify-between gap-2 text-[11px] text-base-content/60">
                        <span className="truncate">{task.detail ?? ''}</span>
                        {pct !== null && (
                          <span className="shrink-0 tabular-nums">
                            {t('common:task_center.progress_label', {
                              current: task.progressCurrent,
                              total: task.progressTotal,
                              pct,
                            })}
                          </span>
                        )}
                      </div>
                    )}
                    {task.status === 'running' && (
                      <progress
                        className="progress progress-primary h-1 w-full"
                        value={pct ?? undefined}
                        max={100}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          )}

          {showDownloads && recentDownloads.length > 0 && (
            <div className="space-y-1.5">
              {tab === 'all' && (
                <p className="px-0.5 text-[10px] font-semibold uppercase tracking-wide text-base-content/45">
                  {t('layout:task_center.tab_downloads', 'Downloads')}
                </p>
              )}
              {recentDownloads.map((item) => {
                const active = isDownloadActive(item);
                const pct =
                  item.bytes_total && item.bytes_total > 0
                    ? Math.min(100, Math.round((item.bytes_received / item.bytes_total) * 100))
                    : null;
                const speed = active ? formatSpeed(getDownloadSpeedBps(item.id)) : '';
                return (
                  <div
                    key={item.id}
                    className="space-y-1 rounded-lg border border-base-content/10 bg-base-200/40 px-2.5 py-2"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        <Download
                          size={13}
                          className="shrink-0 text-base-content/60"
                          aria-hidden="true"
                        />
                        <span className="truncate text-xs font-medium text-base-content">
                          {item.filename}
                        </span>
                      </div>
                      <span
                        className={`badge badge-xs shrink-0 ${downloadBadgeClass(item.status)}`}
                      >
                        {formatDownloadStatus(item.status)}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 text-[11px] text-base-content/60">
                      <span className="truncate tabular-nums">
                        {formatBytes(item.bytes_received)}
                        {item.bytes_total ? ` / ${formatBytes(item.bytes_total)}` : ''}
                        {speed ? ` · ${speed}` : ''}
                      </span>
                      <div className="flex shrink-0 items-center gap-1">
                        {active && (
                          <button
                            type="button"
                            className="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 text-base-content/60"
                            onClick={() => void handleCancelDownload(item.id)}
                            title={t('common:actions.cancel', 'Cancel')}
                          >
                            <X size={11} aria-hidden="true" />
                          </button>
                        )}
                        {item.status === 'failed' && (
                          <button
                            type="button"
                            className="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 text-base-content/60"
                            onClick={() => void handleRetryDownload(item.id)}
                            title={t('common:actions.retry', 'Retry')}
                          >
                            <RotateCcw size={11} aria-hidden="true" />
                          </button>
                        )}
                      </div>
                    </div>
                    {active && (
                      <progress
                        className="progress progress-primary h-1 w-full"
                        value={pct ?? undefined}
                        max={100}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          )}

          {!hasAny && (
            <div className="flex flex-col items-center justify-center gap-1.5 py-6 text-center text-xs text-base-content/55">
              <Activity size={20} className="opacity-40" aria-hidden="true" />
              <p>{t('layout:task_center.empty', 'All caught up — nothing running right now.')}</p>
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-base-content/10 bg-base-200/30 px-3 py-2">
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1 text-[11px] text-base-content/75 hover:text-base-content"
            onClick={() => {
              onClose();
              onOpenDownloads();
            }}
          >
            <Download size={12} aria-hidden="true" />
            {t('layout:task_center.open_downloads', 'Open Downloads')}
          </button>
          <span className="text-[10px] text-base-content/45">
            {activeDownloads.length > 0 || runningTasksCount > 0
              ? t('layout:task_center.active_summary', {
                  count: activeDownloads.length + runningTasksCount,
                  defaultValue: `${activeDownloads.length + runningTasksCount} active`,
                })
              : t('layout:task_center.idle', 'Idle')}
          </span>
        </div>
      </LiquidSurface>
    </div>,
    document.body,
  );
}
