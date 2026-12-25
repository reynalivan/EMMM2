import { useQuery } from '@tanstack/react-query';
import { Copy, FolderSearch, RefreshCw, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { FrameDumpReportDto } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

interface FrameDumpInspectorSectionProps {
  gameId: string | null;
}

export function FrameDumpInspectorSection({ gameId }: FrameDumpInspectorSectionProps) {
  const { t } = useTranslation(['settings']);
  const addToast = useToastStore((state) => state.addToast);
  const [permanentDelete, setPermanentDelete] = useState(false);
  const [busyDump, setBusyDump] = useState<string | null>(null);
  const [activeReport, setActiveReport] = useState<FrameDumpReportDto | null>(null);
  const [pendingDeleteName, setPendingDeleteName] = useState<string | null>(null);

  const dumpsQuery = useQuery({
    queryKey: ['frameDumps', gameId],
    queryFn: () => commands.listFrameDumps(gameId!),
    enabled: false,
  });

  const handleInspect = async (name: string) => {
    if (!gameId) return;
    setBusyDump(name);
    try {
      const report = await commands.inspectFrameDump(gameId, name);
      setActiveReport(report);
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setBusyDump(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!gameId || !pendingDeleteName) return;
    const name = pendingDeleteName;
    setPendingDeleteName(null);
    setBusyDump(name);
    try {
      const res = await commands.deleteFrameDumps(gameId, [name], permanentDelete);
      addToast(
        'success',
        t('settings:maintenance.frame_dumps.deleted', {
          count: res.deleted_names.length,
          size: formatBytes(res.reclaimed_bytes),
        }),
      );
      if (activeReport?.name === name) {
        setActiveReport(null);
      }
      await dumpsQuery.refetch();
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setBusyDump(null);
    }
  };

  const handleCopyHashes = async () => {
    if (!activeReport) return;
    const text = activeReport.hashes.map((h) => `${h.slot}=${h.hash}`).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      addToast('success', t('settings:maintenance.frame_dumps.copied'));
    } catch (error) {
      addToast('error', formatAppError(error));
    }
  };

  const dumps = dumpsQuery.data;

  return (
    <SettingsSection
      id="frame-dump-inspector-heading"
      title={t('settings:maintenance.frame_dumps.title')}
      description={t('settings:maintenance.frame_dumps.desc')}
      action={
        <button
          type="button"
          className="btn btn-outline btn-sm shrink-0 gap-1.5 whitespace-nowrap"
          disabled={!gameId || dumpsQuery.isFetching}
          onClick={() => void dumpsQuery.refetch()}
        >
          <RefreshCw
            size={14}
            aria-hidden="true"
            className={dumpsQuery.isFetching ? 'animate-spin' : undefined}
          />
          {t('settings:maintenance.frame_dumps.scan')}
        </button>
      }
    >
      {dumpsQuery.isError && (
        <div role="alert" className="alert alert-error py-2 text-xs">
          <span>{formatAppError(dumpsQuery.error)}</span>
        </div>
      )}

      {dumps && (
        <div className="space-y-3 text-xs">
          {dumps.length === 0 ? (
            <p className="text-base-content/65">{t('settings:maintenance.frame_dumps.empty')}</p>
          ) : (
            <>
              <label className="flex cursor-pointer items-center gap-2 text-base-content/75">
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs"
                  checked={permanentDelete}
                  onChange={(e) => setPermanentDelete(e.target.checked)}
                />
                <span>{t('settings:maintenance.frame_dumps.permanent_delete')}</span>
              </label>
              <ul className="space-y-1.5">
                {dumps.map((dump) => (
                  <li
                    key={dump.name}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5"
                  >
                    <div className="min-w-0">
                      <p className="truncate font-mono font-medium">{dump.name}</p>
                      <p className="text-base-content/65">
                        {formatBytes(dump.size_bytes)} ·{' '}
                        {t('settings:maintenance.frame_dumps.file_count', {
                          count: dump.file_count,
                        })}
                        {dump.is_truncated ? ' (capped)' : ''}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <button
                        type="button"
                        className="btn btn-xs btn-outline gap-1"
                        disabled={busyDump === dump.name}
                        onClick={() => void handleInspect(dump.name)}
                      >
                        <FolderSearch size={12} aria-hidden="true" />
                        {t('settings:maintenance.frame_dumps.inspect')}
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-error btn-outline gap-1"
                        disabled={busyDump === dump.name}
                        onClick={() => setPendingDeleteName(dump.name)}
                      >
                        <Trash2 size={12} aria-hidden="true" />
                        {t('settings:maintenance.frame_dumps.delete')}
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </>
          )}

          {activeReport && (
            <div className="space-y-2 rounded-lg border border-base-content/10 bg-base-200/30 p-3">
              <div className="flex items-center justify-between gap-2">
                <p className="font-mono font-semibold">{activeReport.name}</p>
                <button
                  type="button"
                  className="btn btn-xs btn-ghost gap-1"
                  onClick={() => void handleCopyHashes()}
                >
                  <Copy size={12} aria-hidden="true" />
                  {t('settings:maintenance.frame_dumps.copy_hashes')}
                </button>
              </div>
              {activeReport.matched_objects.length > 0 && (
                <p className="text-base-content/80">
                  {t('settings:maintenance.frame_dumps.matched')}:{' '}
                  {activeReport.matched_objects.join(', ')}
                </p>
              )}
              <ul className="max-h-48 space-y-1 overflow-y-auto font-mono">
                {activeReport.hashes.map((entry) => (
                  <li
                    key={`${entry.slot}:${entry.hash}`}
                    className="flex items-center justify-between gap-2"
                  >
                    <span>
                      {entry.slot}={entry.hash} ({entry.resource_kind})
                    </span>
                    <span className="truncate text-base-content/60">
                      {entry.matched_object_name ?? entry.sample_file}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}

      {pendingDeleteName &&
        (() => {
          const target = dumps?.find((d) => d.name === pendingDeleteName);
          return (
            <dialog
              open
              className="modal modal-bottom sm:modal-middle"
              onClose={() => setPendingDeleteName(null)}
            >
              <div className="modal-box max-w-md border border-base-content/10 bg-base-100 shadow-none">
                <h3 className="text-base font-medium">
                  {t('settings:maintenance.frame_dumps.confirm_title')}
                </h3>
                <p className="py-3 text-sm text-base-content/80">
                  {t('settings:maintenance.frame_dumps.confirm_body', {
                    name: pendingDeleteName,
                    size: target ? formatBytes(target.size_bytes) : '—',
                    files: target?.file_count ?? 0,
                  })}
                </p>
                {permanentDelete && (
                  <p className="text-xs font-medium text-error">
                    {t('settings:maintenance.frame_dumps.confirm_permanent_warn')}
                  </p>
                )}
                <div className="modal-action">
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm"
                    onClick={() => setPendingDeleteName(null)}
                  >
                    {t('settings:maintenance.frame_dumps.cancel')}
                  </button>
                  <button
                    type="button"
                    className="btn btn-error btn-sm"
                    onClick={() => void handleConfirmDelete()}
                  >
                    {t('settings:maintenance.frame_dumps.confirm_delete')}
                  </button>
                </div>
              </div>
              <form method="dialog" className="modal-backdrop bg-overlay-mask">
                <button type="submit" onClick={() => setPendingDeleteName(null)}>
                  {t('settings:maintenance.frame_dumps.cancel')}
                </button>
              </form>
            </dialog>
          );
        })()}
    </SettingsSection>
  );
}
