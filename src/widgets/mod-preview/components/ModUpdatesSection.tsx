import { useEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useQueryClient } from '@tanstack/react-query';
import { ArrowUpCircle, Download, RefreshCw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  CarryoverOptionsControl,
  DEFAULT_UPDATE_CARRYOVER,
  matchUpdateCandidates,
  modUpdateKeys,
  useCancelPendingGameUpdate,
  useCheckModUpdates,
  useDismissModUpdate,
  useDownloadModUpdateFile,
  useModUpdates,
  usePendingGameUpdates,
} from '@/entities/mod';
import {
  commands,
  type ArchiveCandidateMatchDto,
  type DiscoverFileEntryDto,
  type UpdateCarryoverOptions,
} from '@/shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import { useOnlineStatus } from '@/shared/lib/hooks/useOnlineStatus';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';

interface ModUpdatesSectionProps {
  gameId: string | null;
  folderPath: string | null;
  safeModeActive?: boolean;
  hideWhenIdle?: boolean;
}

interface UpdateProgressEvent {
  gameId: string;
  checked: number;
  total: number;
  updatesFound: number;
}

function normalizePath(path: string): string {
  return path.replace(/\\/g, '/').toLowerCase();
}

export default function ModUpdatesSection({
  gameId,
  folderPath,
  safeModeActive = false,
  hideWhenIdle = false,
}: ModUpdatesSectionProps) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const [downloadingFileId, setDownloadingFileId] = useState<number | null>(null);
  const [installingFileId, setInstallingFileId] = useState<number | null>(null);
  const [carryover, setCarryover] = useState<UpdateCarryoverOptions>(DEFAULT_UPDATE_CARRYOVER);
  const isOffline = !useOnlineStatus();
  const [progress, setProgress] = useState<UpdateProgressEvent | null>(null);
  const [matchByFileId, setMatchByFileId] = useState<Record<number, ArchiveCandidateMatchDto>>({});

  const { data: updatesData } = useModUpdates(gameId);
  const { data: pendingQueueData } = usePendingGameUpdates(gameId);
  const updates = useMemo(() => (Array.isArray(updatesData) ? updatesData : []), [updatesData]);
  const pendingQueue = Array.isArray(pendingQueueData) ? pendingQueueData : [];
  const cancelPendingMutation = useCancelPendingGameUpdate(gameId);
  const checkMutation = useCheckModUpdates(gameId);
  const dismissMutation = useDismissModUpdate(gameId);
  const downloadMutation = useDownloadModUpdateFile(gameId);

  const pendingQueueCount = pendingQueue.length;

  useEffect(() => {
    if (
      !gameId ||
      pendingQueueCount === 0 ||
      isDemoMode ||
      typeof commands.discoverFlushReadyGameUpdates !== 'function'
    ) {
      return;
    }
    const flushReady = () => {
      void commands
        .discoverFlushReadyGameUpdates()
        .then((flushed) => {
          if (Array.isArray(flushed) && flushed.length > 0) {
            void publishQueryInvalidations(
              queryClient,
              [['pending-game-updates', gameId], modUpdateKeys.game(gameId)],
              'active',
            );
          }
        })
        .catch(() => {
          // Best-effort flush on window focus; server retries when game exits.
        });
    };
    window.addEventListener('focus', flushReady);
    return () => {
      window.removeEventListener('focus', flushReady);
    };
  }, [gameId, pendingQueueCount, queryClient]);

  useEffect(() => {
    if (!gameId || isDemoMode) return;
    let active = true;
    let unlisten: (() => void) | undefined;

    void listen<UpdateProgressEvent>('mod-updates:progress', (event) => {
      if (!active || event.payload.gameId !== gameId) return;
      setProgress(event.payload);
    }).then((dispose) => {
      if (active) unlisten = dispose;
      else dispose();
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [gameId]);

  const entry = useMemo(() => {
    if (!folderPath) return null;
    const target = normalizePath(folderPath);
    return (updates ?? []).find((item) => normalizePath(item.folder_path) === target) ?? null;
  }, [updates, folderPath]);

  const matchCacheKey =
    entry?.status === 'available'
      ? `${entry.mod_id}:${entry.remote_date_modified ?? 'none'}`
      : null;
  const entryRef = useRef(entry);
  useEffect(() => {
    entryRef.current = entry;
  }, [entry]);

  useEffect(() => {
    const currentEntry = entryRef.current;
    if (!currentEntry || currentEntry.status !== 'available' || !matchCacheKey || isDemoMode) {
      setMatchByFileId({});
      return;
    }
    const candidateFiles = [...currentEntry.diff.changed, ...currentEntry.diff.added];
    if (candidateFiles.length === 0 || typeof matchUpdateCandidates !== 'function') {
      setMatchByFileId({});
      return;
    }
    let active = true;
    const dtoCandidates: DiscoverFileEntryDto[] = candidateFiles.map((file) => ({
      id: file.file_id,
      file_name: file.file_name,
      filesize: file.filesize,
      download_url: file.download_url,
      download_count: 0,
      md5: file.md5,
      av_result: null,
      date_added: file.date_added,
    }));

    const loadMatches = async () => {
      const candidateListings: Record<string, string[]> = {};
      if (typeof commands.discoverGetFileContents === 'function') {
        await Promise.all(
          candidateFiles.map(async (file) => {
            try {
              const lines = await commands.discoverGetFileContents(file.file_id);
              if (Array.isArray(lines) && lines.length > 0) {
                candidateListings[String(file.file_id)] = lines;
              }
            } catch {
              // Best-effort listing fetch; matcher still evaluates metadata & duplicate ID vetoes.
            }
          }),
        );
      }
      if (!active) return;
      try {
        const matches = await matchUpdateCandidates(null, [], dtoCandidates, candidateListings);
        if (!active || !Array.isArray(matches)) return;
        const next: Record<number, ArchiveCandidateMatchDto> = {};
        for (const m of matches) {
          next[m.file_id] = m;
        }
        setMatchByFileId(next);
      } catch {
        if (active) setMatchByFileId({});
      }
    };

    void loadMatches();
    return () => {
      active = false;
    };
  }, [gameId, matchCacheKey]);

  if (!gameId || !folderPath) return null;
  if (safeModeActive && entry && !entry.is_safe) return null;

  const isAvailable = entry?.status === 'available';
  const changedCount = (entry?.diff.added.length ?? 0) + (entry?.diff.changed.length ?? 0);

  const handleCheck = () => {
    setProgress(null);
    checkMutation.mutate(
      { modIds: entry ? [entry.mod_id] : undefined, force: true },
      {
        onSuccess: (summary) => {
          if (summary.updates_found > 0) {
            toast.info(t('preview:mod_updates.found_toast', { count: summary.updates_found }));
          } else {
            toast.success(t('preview:mod_updates.up_to_date'));
          }
        },
        onError: (err) => {
          toast.error(t('preview:mod_updates.check_failed', { error: formatAppError(err) }));
        },
        onSettled: () => setProgress(null),
      },
    );
  };

  const handleDownload = (fileId: number, fileName: string) => {
    if (!entry) return;
    setDownloadingFileId(fileId);
    downloadMutation.mutate(
      { modId: entry.mod_id, fileId },
      {
        onSuccess: () => {
          toast.success(t('preview:mod_updates.queued_toast', { name: fileName }));
        },
        onError: (err) => {
          toast.error(t('preview:mod_updates.download_failed', { error: formatAppError(err) }));
        },
        onSettled: () => setDownloadingFileId(null),
      },
    );
  };

  const handleDismiss = () => {
    if (!entry) return;
    dismissMutation.mutate(entry.mod_id, {
      onError: (err) => {
        toast.error(t('preview:mod_updates.dismiss_failed', { error: formatAppError(err) }));
      },
    });
  };

  const handleInstallUpdate = async (fileId: number) => {
    if (!entry || !gameId || typeof commands.discoverUpdateMod !== 'function') return;
    setInstallingFileId(fileId);
    try {
      const result = await commands.discoverUpdateMod(gameId, entry.mod_id, fileId, carryover);
      void publishQueryInvalidations(
        queryClient,
        [
          modUpdateKeys.game(gameId),
          ['discover-mod-backups', gameId],
          ['discover-known-ids', gameId],
        ],
        'active',
      );
      void publishQueryScopes(
        queryClient,
        ['workspaceViewModel', 'folderStructure', 'thumbnails', 'previewDetails'],
        'active',
      );
      const summary = result?.carryover;
      if (summary && summary.skipped_ini_conflicts.length > 0) {
        toast.warning(
          t('preview:mod_updates.updated_with_ini_conflicts', {
            count: summary.skipped_ini_conflicts.length,
            defaultValue: `Updated cleanly; ${summary.skipped_ini_conflicts.length} keybind(s) skipped due to conflicts.`,
          }),
        );
      } else {
        toast.success(
          t('preview:mod_updates.updated_toast', {
            keybinds: summary?.carried_ini_keybinds ?? 0,
            defaultValue: `Updated mod (carried ${summary?.carried_ini_keybinds ?? 0} INI keybind(s)).`,
          }),
        );
      }
    } catch (err) {
      toast.error(t('preview:mod_updates.download_failed', { error: formatAppError(err) }));
    } finally {
      setInstallingFileId(null);
    }
  };

  if (hideWhenIdle && entry?.status !== 'available' && pendingQueue.length === 0) {
    return null;
  }

  return (
    <section className="mt-2 border-t border-base-content/8 pt-2">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5">
          <ArrowUpCircle
            size={14}
            className={isAvailable ? 'text-primary' : 'text-base-content/50'}
            aria-hidden="true"
          />
          <h3 className="text-xs font-semibold text-base-content/80">
            {t('preview:mod_updates.title')}
          </h3>
          {isAvailable && (
            <span className="badge badge-primary badge-xs">
              {t('preview:mod_updates.available_badge', { count: changedCount })}
            </span>
          )}
          {entry?.status === 'up_to_date' && (
            <span className="text-[11px] text-success">{t('preview:mod_updates.up_to_date')}</span>
          )}
          {entry?.status === 'error' && (
            <span className="text-[11px] text-error" title={entry.last_error ?? undefined}>
              {t('preview:mod_updates.error_label')}
            </span>
          )}
          {checkMutation.isPending && progress && progress.total > 0 && (
            <span className="text-[11px] text-base-content/60 tabular-nums">
              {progress.checked}/{progress.total}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1">
          {isAvailable && (
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              onClick={handleDismiss}
              disabled={dismissMutation.isPending}
              title={t('preview:mod_updates.dismiss')}
            >
              <X size={12} />
              {t('preview:mod_updates.dismiss')}
            </button>
          )}
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1"
            onClick={handleCheck}
            disabled={checkMutation.isPending || isOffline}
            title={isOffline ? t('preview:mod_updates.offline_hint') : undefined}
          >
            <RefreshCw size={12} className={checkMutation.isPending ? 'animate-spin' : ''} />
            {t('preview:mod_updates.check')}
          </button>
        </div>
      </div>

      {pendingQueue.length > 0 && (
        <div className="mt-2 space-y-1 rounded-lg border border-info/25 bg-info/10 px-2.5 py-2 text-[11px]">
          {pendingQueue.map((queued) => (
            <div key={queued.queue_id} className="flex items-center justify-between gap-2">
              <span className="truncate text-base-content/80">
                {t('preview:mod_updates.pending_waiting_game', {
                  name: queued.mod_name,
                  fileId: queued.file_id,
                })}
              </span>
              <button
                type="button"
                className="btn btn-ghost btn-xs shrink-0"
                disabled={cancelPendingMutation.isPending}
                onClick={() => cancelPendingMutation.mutate(queued.queue_id)}
              >
                <X size={11} />
              </button>
            </div>
          ))}
        </div>
      )}

      {isAvailable && entry && (
        <div className="mt-2 space-y-1.5 rounded-lg border border-primary/20 bg-base-200/40 p-2.5 text-xs">
          {(entry.remote_version || entry.confidence === 'timestamp_only') && (
            <div className="flex flex-wrap items-center gap-2 text-[11px] text-base-content/70">
              {entry.remote_version && (
                <span className="font-mono">
                  {entry.local_version ? `v${entry.local_version} → ` : ''}v{entry.remote_version}
                </span>
              )}
              <span className="badge badge-ghost badge-xs">
                {t(`preview:mod_updates.confidence.${entry.confidence}`)}
              </span>
            </div>
          )}
          <ul className="space-y-1">
            {[...entry.diff.changed, ...entry.diff.added].map((file) => {
              const candidateMatch = matchByFileId[file.file_id];
              const vetoReason = candidateMatch?.veto_reason ?? null;
              return (
                <li
                  key={`${file.change_kind}-${file.file_id}`}
                  className="flex items-center justify-between gap-2"
                >
                  <div className="min-w-0">
                    <span
                      className={`badge badge-xs mr-1.5 ${
                        file.change_kind === 'added' ? 'badge-info' : 'badge-warning'
                      }`}
                    >
                      {t(`preview:mod_updates.kind.${file.change_kind}`)}
                    </span>
                    {vetoReason && (
                      <span
                        className="badge badge-error badge-outline badge-xs mr-1.5"
                        title={t(`preview:mod_updates.veto.${vetoReason}`)}
                      >
                        {t('preview:mod_updates.veto_badge')}
                      </span>
                    )}
                    <span className="truncate font-mono text-[11px]">{file.file_name}</span>
                    <span className="ml-1.5 text-[11px] text-base-content/55 tabular-nums">
                      {formatBytes(file.filesize)}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {typeof commands.discoverUpdateMod === 'function' ? (
                      <button
                        type="button"
                        className="btn btn-success btn-xs gap-1"
                        disabled={installingFileId === file.file_id || isOffline}
                        onClick={() => void handleInstallUpdate(file.file_id)}
                      >
                        <ArrowUpCircle size={11} />
                        {t('preview:mod_updates.install_update', 'Update')}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="btn btn-primary btn-xs shrink-0 gap-1"
                        disabled={downloadingFileId === file.file_id || isOffline}
                        onClick={() => handleDownload(file.file_id, file.file_name)}
                      >
                        <Download size={11} />
                        {t('preview:mod_updates.download')}
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
            {entry.diff.removed.map((file) => (
              <li
                key={`removed-${file.file_id}`}
                className="flex items-center gap-1.5 text-[11px] text-base-content/55"
              >
                <span className="badge badge-ghost badge-xs">
                  {t('preview:mod_updates.kind.removed')}
                </span>
                <span className="truncate font-mono line-through">{file.file_name}</span>
              </li>
            ))}
          </ul>
          {entry.modified_locally && (
            <div className="flex flex-wrap items-center gap-1.5 border-t border-warning/25 pt-2">
              <span className="badge badge-warning badge-xs">
                {t('preview:mod_updates.modified_locally_badge', 'Modified locally')}
              </span>
              {typeof commands.discoverAcceptLocalChanges === 'function' && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs ml-auto"
                  onClick={() => {
                    void commands
                      .discoverAcceptLocalChanges(gameId, entry.mod_id, entry.folder_path)
                      .then(() => {
                        void publishQueryInvalidations(
                          queryClient,
                          [modUpdateKeys.game(gameId)],
                          'active',
                        );
                        toast.success(
                          t(
                            'preview:mod_updates.accept_local_done',
                            'Accepted current local edits for update checks',
                          ),
                        );
                      })
                      .catch((err) => toast.error(formatAppError(err)));
                  }}
                >
                  {t('preview:mod_updates.accept_local_btn', 'Accept local edits')}
                </button>
              )}
            </div>
          )}
          <details className="border-t border-base-content/10 pt-2 text-[11px]">
            <summary className="cursor-pointer select-none font-medium text-base-content/65 hover:text-base-content">
              {t('preview:mod_updates.options_label', 'Options')}
            </summary>
            <div className="mt-2 space-y-2">
              <CarryoverOptionsControl
                value={carryover}
                onChange={setCarryover}
                disabled={installingFileId !== null}
                labelPrefix="preview:mod_updates.carryover"
                className="flex flex-wrap gap-x-3 gap-y-1 text-[11px] text-base-content/75"
              />
              <div className="flex flex-wrap items-center gap-1.5">
                {typeof commands.discoverUpdateMod === 'function' &&
                  [...entry.diff.changed, ...entry.diff.added].map((file) => (
                    <button
                      key={`dl-only-${file.file_id}`}
                      type="button"
                      className="btn btn-ghost btn-xs gap-1"
                      title={file.file_name}
                      disabled={downloadingFileId === file.file_id || isOffline}
                      onClick={() => handleDownload(file.file_id, file.file_name)}
                    >
                      <Download size={10} />
                      <span>{t('preview:mod_updates.download')}</span>
                    </button>
                  ))}
                {typeof commands.discoverSetPrearmedIgnore === 'function' && (
                  <button
                    type="button"
                    className={`btn btn-xs ml-auto ${
                      entry.prearmed_next_update ? 'btn-warning btn-outline' : 'btn-ghost'
                    }`}
                    onClick={() => {
                      const nextArmed = !entry.prearmed_next_update;
                      void commands
                        .discoverSetPrearmedIgnore(entry.mod_id, nextArmed)
                        .then(() => {
                          void publishQueryInvalidations(
                            queryClient,
                            [modUpdateKeys.game(gameId)],
                            'active',
                          );
                          toast.info(
                            nextArmed
                              ? t(
                                  'preview:mod_updates.prearm_ignore_active',
                                  'Skipping next update',
                                )
                              : t(
                                  'preview:mod_updates.prearm_ignore_cleared',
                                  'Auto-skip turned off',
                                ),
                          );
                        })
                        .catch((err) => toast.error(formatAppError(err)));
                    }}
                  >
                    {entry.prearmed_next_update
                      ? t('preview:mod_updates.prearm_ignore_active', 'Skipping next update')
                      : t('preview:mod_updates.prearm_ignore_btn', 'Skip next update')}
                  </button>
                )}
              </div>
            </div>
          </details>
          {Array.isArray(entry.available_newer_files) && entry.available_newer_files.length > 0 && (
            <details className="border-t border-base-content/10 pt-2 text-[11px] text-base-content/70">
              <summary className="cursor-pointer select-none font-medium hover:text-base-content">
                {t('preview:mod_updates.newer_files_summary', {
                  count: entry.available_newer_files.length,
                  defaultValue: `${entry.available_newer_files.length} newer addon/other file(s) on page`,
                })}
              </summary>
              <ul className="mt-1.5 space-y-1 pl-2">
                {entry.available_newer_files.map((extra) => (
                  <li key={extra.file_id} className="flex items-center justify-between gap-2">
                    <span className="truncate font-mono">{extra.file_name}</span>
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs shrink-0 gap-1"
                      disabled={downloadingFileId === extra.file_id || isOffline}
                      onClick={() => handleDownload(extra.file_id, extra.file_name)}
                    >
                      <Download size={10} />
                      {t('preview:mod_updates.download')}
                    </button>
                  </li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
    </section>
  );
}
