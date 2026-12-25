import { useEffect, useMemo, useRef, useState } from 'react';
import { ArchiveRestore, FolderArchive, Loader2, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '@/shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';
import {
  useDeleteAllModBackups,
  useDeleteModBackup,
  useDiscoverModBackups,
  useRestoreModBackup,
} from '../../hooks/useDiscoverData';

function formatIsoDate(raw: string): string {
  const ms = Date.parse(raw);
  if (!Number.isFinite(ms)) return raw;
  return new Date(ms).toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

interface DiscoverBackupsSectionProps {
  gameId: string;
  isRunningBatch: boolean;
}

export function DiscoverBackupsSection({ gameId, isRunningBatch }: DiscoverBackupsSectionProps) {
  const { t } = useTranslation('discover');
  const { data: backups = [], isLoading: loadingBackups } = useDiscoverModBackups(gameId);
  const deleteBackupMutation = useDeleteModBackup(gameId);
  const deleteAllBackupsMutation = useDeleteAllModBackups(gameId);
  const restoreBackupMutation = useRestoreModBackup(gameId);

  const [confirmDeleteAllBackups, setConfirmDeleteAllBackups] = useState(false);
  const [restoringBackupId, setRestoringBackupId] = useState<string | null>(null);
  const gameIdRef = useRef(gameId);

  useEffect(() => {
    gameIdRef.current = gameId;
    setConfirmDeleteAllBackups(false);
    setRestoringBackupId(null);
  }, [gameId]);

  const totalBackupBytes = useMemo(
    () => backups.reduce((sum, b) => sum + b.size_bytes, 0),
    [backups],
  );

  return (
    <section className="space-y-3 rounded-xl border border-base-content/10 bg-base-200 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ArchiveRestore className="h-4 w-4 text-base-content/70" aria-hidden="true" />
          <h3 className="text-xs font-semibold text-base-content">{t('updates.backups_title')}</h3>
          {backups.length > 0 && (
            <span className="font-mono text-[11px] text-base-content/65 tabular-nums">
              {t('updates.backups_summary', {
                count: backups.length,
                size: formatBytes(totalBackupBytes),
              })}
            </span>
          )}
        </div>

        {backups.length > 0 && (
          <button
            type="button"
            disabled={deleteAllBackupsMutation.isPending || isRunningBatch}
            onClick={() => setConfirmDeleteAllBackups(true)}
            className="btn btn-ghost btn-xs gap-1 text-error hover:bg-error/10"
          >
            <Trash2 className="h-3 w-3" aria-hidden="true" />
            <span>{t('updates.delete_all_backups')}</span>
          </button>
        )}
      </div>

      {confirmDeleteAllBackups && backups.length > 0 && (
        <div className="rounded-lg border border-error/30 bg-error/10 p-3 text-xs">
          <p className="text-base-content/85">
            {t('updates.confirm_delete_all_backups', {
              count: backups.length,
              size: formatBytes(totalBackupBytes),
            })}
          </p>
          <div className="mt-2.5 flex items-center gap-2">
            <button
              type="button"
              disabled={deleteAllBackupsMutation.isPending}
              onClick={() => {
                const requestGameId = gameId;
                deleteAllBackupsMutation.mutate(undefined, {
                  onSuccess: (count) => {
                    if (gameIdRef.current !== requestGameId) return;
                    setConfirmDeleteAllBackups(false);
                    toast.success(t('updates.deleted_all_backups_toast', { count }));
                  },
                  onError: (err) => {
                    if (gameIdRef.current !== requestGameId) return;
                    toast.error(formatAppError(err));
                  },
                });
              }}
              className="btn btn-error btn-xs"
            >
              {t('updates.delete_all_backups')}
            </button>
            <button
              type="button"
              onClick={() => setConfirmDeleteAllBackups(false)}
              className="btn btn-ghost btn-xs border border-base-content/10"
            >
              {t('updates.confirm_cancel')}
            </button>
          </div>
        </div>
      )}

      {loadingBackups ? (
        <div className="h-12 animate-pulse rounded-lg bg-base-300/60" />
      ) : backups.length === 0 ? (
        <p className="text-xs text-base-content/60">{t('updates.backups_empty')}</p>
      ) : (
        <div className="space-y-1.5">
          {backups.map((backup) => (
            <div
              key={backup.backup_id}
              className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-base-content/10 bg-base-100 px-3 py-2 text-xs"
            >
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <FolderArchive
                    className="h-3.5 w-3.5 shrink-0 text-base-content/60"
                    aria-hidden="true"
                  />
                  <span className="truncate font-medium text-base-content">{backup.mod_name}</span>
                  {backup.previous_version && (
                    <span className="badge badge-ghost badge-xs font-mono">
                      v{backup.previous_version.replace(/^v/i, '')}
                    </span>
                  )}
                  <span className="font-mono text-[11px] text-base-content/60 tabular-nums">
                    {formatBytes(backup.size_bytes)}
                  </span>
                  <span className="text-[11px] text-base-content/55">
                    {formatIsoDate(backup.created_at)}
                  </span>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  disabled={
                    restoreBackupMutation.isPending ||
                    deleteBackupMutation.isPending ||
                    isRunningBatch ||
                    restoringBackupId !== null
                  }
                  onClick={() => {
                    const requestGameId = gameId;
                    setRestoringBackupId(backup.backup_id);
                    restoreBackupMutation.mutate(backup.backup_id, {
                      onSuccess: () => {
                        if (gameIdRef.current !== requestGameId) return;
                        toast.success(
                          t('updates.restored_backup_toast', { name: backup.mod_name }),
                        );
                      },
                      onError: (err) => {
                        if (gameIdRef.current !== requestGameId) return;
                        toast.error(formatAppError(err));
                      },
                      onSettled: () => {
                        if (gameIdRef.current !== requestGameId) return;
                        setRestoringBackupId(null);
                      },
                    });
                  }}
                  className="btn btn-ghost btn-xs gap-1 text-primary hover:bg-primary/10"
                >
                  {restoringBackupId === backup.backup_id ? (
                    <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <ArchiveRestore className="h-3 w-3" aria-hidden="true" />
                  )}
                  <span>{t('updates.restore_backup')}</span>
                </button>

                <button
                  type="button"
                  disabled={
                    deleteBackupMutation.isPending ||
                    restoreBackupMutation.isPending ||
                    isRunningBatch ||
                    restoringBackupId === backup.backup_id
                  }
                  onClick={() => {
                    const requestGameId = gameId;
                    deleteBackupMutation.mutate(backup.backup_id, {
                      onSuccess: () => {
                        if (gameIdRef.current !== requestGameId) return;
                        toast.success(t('updates.deleted_backup_toast', { name: backup.mod_name }));
                      },
                      onError: (err) => {
                        if (gameIdRef.current !== requestGameId) return;
                        toast.error(formatAppError(err));
                      },
                    });
                  }}
                  className="btn btn-ghost btn-xs gap-1 text-error hover:bg-error/10"
                >
                  <Trash2 className="h-3 w-3" aria-hidden="true" />
                  <span>{t('updates.delete_backup')}</span>
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
