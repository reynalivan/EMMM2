import { useCallback, useEffect, useState } from 'react';
import { Copy, LoaderCircle, Scissors, Sparkles, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { ResourceDedupeReport } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import type { GameModTarget } from '@/shared/lib/fetchGameModTargets';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useTaskCenterStore } from '@/shared/model/taskCenterStore';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { toast } from '@/shared/ui/toast';

export interface ResourceDedupeModalProps {
  open: boolean;
  gameId: string | null;
  targets: GameModTarget[];
  onClose: () => void;
}

interface ScannedModEntry {
  target: GameModTarget;
  report: ResourceDedupeReport;
}

const TASK_ID = 'resource-dedupe-scan';

export function ResourceDedupeModal({ open, gameId, targets, onClose }: ResourceDedupeModalProps) {
  const { t } = useTranslation(['common']);
  const upsertTask = useTaskCenterStore((state) => state.upsertTask);
  const updateTask = useTaskCenterStore((state) => state.updateTask);

  const [scanning, setScanning] = useState(false);
  const [pruningPath, setPruningPath] = useState<string | null>(null);
  const [entries, setEntries] = useState<ScannedModEntry[]>([]);
  const [progress, setProgress] = useState({ current: 0, total: 0 });
  const [scannedCount, setScannedCount] = useState(0);

  const runScan = useCallback(async () => {
    if (!gameId || targets.length === 0) return;
    setScanning(true);
    setEntries([]);
    setProgress({ current: 0, total: targets.length });
    setScannedCount(0);

    upsertTask({
      id: TASK_ID,
      kind: 'resource-dedupe',
      label: t('common:resource_dedupe.task_label', 'Checking mod files'),
      status: 'running',
      detail: `0 / ${targets.length}`,
      progressCurrent: 0,
      progressTotal: targets.length,
    });

    const found: ScannedModEntry[] = [];
    for (let i = 0; i < targets.length; i += 1) {
      const target = targets[i];
      setProgress({ current: i + 1, total: targets.length });
      updateTask(TASK_ID, {
        detail: target.name,
        progressCurrent: i,
        progressTotal: targets.length,
      });
      try {
        const report = await commands.scanModResourceDedupe(gameId, target.folderPath);
        if (report.duplicate_groups.length > 0 || report.noop_switches.length > 0) {
          found.push({ target, report });
        }
      } catch {
        // Skip unreadable folders without aborting the batch scan.
      }
    }

    found.sort((a, b) => b.report.reclaimable_bytes - a.report.reclaimable_bytes);
    setEntries(found);
    setScannedCount(targets.length);
    setScanning(false);

    updateTask(TASK_ID, {
      status: 'done',
      detail: t('common:resource_dedupe.task_findings', { count: found.length }),
      progressCurrent: targets.length,
      progressTotal: targets.length,
    });
  }, [gameId, t, targets, upsertTask, updateTask]);

  useEffect(() => {
    if (open && gameId && targets.length > 0) {
      void runScan();
    }
  }, [open, gameId, targets, runScan]);

  const handlePruneMod = async (entry: ScannedModEntry) => {
    if (!gameId || pruningPath) return;
    setPruningPath(entry.target.folderPath);
    try {
      const res = await commands.pruneModNoopSwitches(gameId, entry.target.folderPath);
      toast.success(
        t('common:resource_dedupe.cleaned_toast', {
          count: res.removed_sections,
          name: entry.target.name,
        }),
      );
      const updatedReport = await commands.scanModResourceDedupe(gameId, entry.target.folderPath);
      setEntries((prev) =>
        prev
          .map((item) =>
            item.target.folderPath === entry.target.folderPath
              ? { ...item, report: updatedReport }
              : item,
          )
          .filter(
            (item) =>
              item.report.duplicate_groups.length > 0 || item.report.noop_switches.length > 0,
          ),
      );
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setPruningPath(null);
    }
  };

  if (!open) return null;

  const totalReclaimable = entries.reduce((sum, item) => sum + item.report.reclaimable_bytes, 0);
  const totalNoop = entries.reduce((sum, item) => sum + item.report.noop_switches.length, 0);

  return (
    <AppModal
      open={open}
      onClose={scanning ? () => undefined : onClose}
      title="Clean Up Mod Files"
      size="wide"
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/70">
          <span>
            {scanning
              ? t('common:resource_dedupe.scanning', {
                  current: progress.current,
                  total: progress.total,
                })
              : t('common:resource_dedupe.summary', {
                  scanned: scannedCount,
                  extra: formatBytes(totalReclaimable),
                  unused: totalNoop,
                })}
          </span>
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1"
            disabled={scanning || targets.length === 0}
            onClick={() => void runScan()}
          >
            {scanning ? (
              <LoaderCircle size={12} className="animate-spin" />
            ) : (
              <Sparkles size={12} />
            )}
            {t('common:resource_dedupe.rescan', 'Rescan')}
          </button>
        </div>

        {scanning && (
          <progress
            className="progress progress-primary h-1.5 w-full"
            value={progress.total > 0 ? Math.round((progress.current / progress.total) * 100) : 0}
            max={100}
          />
        )}

        <div className="max-h-[55vh] space-y-2.5 overflow-y-auto pr-1">
          {!scanning && entries.length === 0 && (
            <div className="flex flex-col items-center justify-center gap-1.5 rounded-xl border border-base-content/10 bg-base-200/30 py-8 text-xs text-base-content/55">
              <Copy size={20} className="opacity-40" aria-hidden="true" />
              <p>
                {t(
                  'common:resource_dedupe.empty',
                  'Everything looks clean — no extra copies or unused shortcuts found.',
                )}
              </p>
            </div>
          )}

          {entries.map((entry) => (
            <article
              key={entry.target.folderPath}
              className="space-y-2 rounded-xl border border-base-content/10 bg-base-200/30 p-3"
            >
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0">
                  <h4 className="truncate text-sm font-semibold text-base-content">
                    {entry.target.name}
                  </h4>
                  <p className="text-[11px] text-base-content/60">
                    {t('common:resource_dedupe.entry_summary', {
                      groups: entry.report.duplicate_groups.length,
                      extra: formatBytes(entry.report.reclaimable_bytes),
                      unused: entry.report.noop_switches.length,
                    })}
                  </p>
                </div>
                {entry.report.noop_switches.length > 0 && (
                  <button
                    type="button"
                    className="btn btn-outline btn-xs gap-1"
                    disabled={pruningPath !== null}
                    onClick={() => void handlePruneMod(entry)}
                  >
                    {pruningPath === entry.target.folderPath ? (
                      <LoaderCircle size={12} className="animate-spin" />
                    ) : (
                      <Scissors size={12} />
                    )}
                    {t('common:resource_dedupe.clean_up', 'Clean Up')}
                  </button>
                )}
              </div>

              {entry.report.noop_switches.length > 0 && (
                <ul className="space-y-1 rounded-lg border border-base-content/10 bg-base-100/60 p-2 text-[11px]">
                  {entry.report.noop_switches.map((sw, idx) => (
                    <li
                      key={`${sw.ini_path}:${sw.section_name}:${idx}`}
                      className="flex flex-wrap gap-2"
                    >
                      <code className="font-mono font-semibold text-warning">
                        [{sw.section_name}]
                      </code>
                      <span className="text-base-content/60">{sw.ini_path}</span>
                      <span className="text-base-content/50">— {sw.reason}</span>
                    </li>
                  ))}
                </ul>
              )}

              {entry.report.duplicate_groups.length > 0 && (
                <details className="rounded-lg border border-base-content/10 bg-base-100/50 p-2 text-[11px]">
                  <summary className="cursor-pointer select-none font-medium text-base-content/75">
                    {t('common:resource_dedupe.show_groups', {
                      count: entry.report.duplicate_groups.length,
                    })}
                  </summary>
                  <div className="mt-2 space-y-1.5">
                    {entry.report.duplicate_groups.slice(0, 12).map((group) => (
                      <div key={group.hash} className="space-y-0.5 border-l-2 border-base-300 pl-2">
                        <p className="font-mono text-base-content/75">
                          {t('common:resource_dedupe.group_summary', {
                            copies: group.files.length,
                            size: formatBytes(group.size_bytes),
                            extra: formatBytes(group.reclaimable_bytes),
                          })}
                        </p>
                        <p className="break-all font-mono text-[10px] text-base-content/55">
                          {group.files.join(' · ')}
                        </p>
                      </div>
                    ))}
                  </div>
                </details>
              )}
            </article>
          ))}
        </div>

        <div className="flex justify-end">
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1"
            disabled={scanning}
            onClick={onClose}
          >
            <X size={13} aria-hidden="true" />
            {t('common:actions.close', 'Close')}
          </button>
        </div>
      </div>
    </AppModal>
  );
}
