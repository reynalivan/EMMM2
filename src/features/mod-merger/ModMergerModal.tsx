import { useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, ArrowUp, FolderPlus, Layers } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { FolderEntry, ModMergePreviewDto } from '@/shared/api/tauri/bindings.gen';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { runWithBusy } from '@/shared/lib/runAction';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { useToastStore } from '@/shared/ui/toast';

type MergerTab = 'merge' | 'repair';

export interface ModMergerModalProps {
  open: boolean;
  gameId: string;
  initialSources?: string[];
  defaultOutputName?: string;
  onClose: () => void;
}

export function ModMergerModal({
  open,
  gameId,
  initialSources = [],
  defaultOutputName = '',
  onClose,
}: ModMergerModalProps) {
  const { t } = useTranslation(['settings', 'common']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);

  const [activeTab, setActiveTab] = useState<MergerTab>('merge');
  const [sourcesText, setSourcesText] = useState(() => initialSources.join('\n'));
  const [outputName, setOutputName] = useState(defaultOutputName);
  const [cycleKey, setCycleKey] = useState('F8');
  const [disableSources, setDisableSources] = useState(false);
  const [rollbackFolder, setRollbackFolder] = useState('');
  const [preview, setPreview] = useState<ModMergePreviewDto | null>(null);
  const [autoPreviewing, setAutoPreviewing] = useState(false);
  const [busy, setBusy] = useState(false);

  const [pickerOpen, setPickerOpen] = useState(false);
  const [pickerPath, setPickerPath] = useState('');
  const [pickerEntries, setPickerEntries] = useState<FolderEntry[]>([]);

  const initialKey = initialSources.join('\n');
  useEffect(() => {
    if (!open) return;
    setActiveTab('merge');
    setSourcesText(initialKey);
    setOutputName(defaultOutputName);
    setPreview(null);
    setPickerOpen(false);
  }, [open, initialKey, defaultOutputName]);

  useEffect(() => {
    setDisableSources(false);
    setCycleKey('F8');
    setRollbackFolder('');
    setPickerPath('');
    setPickerEntries([]);
    setPreview(null);
  }, [open, gameId]);

  useEffect(() => {
    if (!open || !pickerOpen || typeof commands.listFolderEntriesCmd !== 'function') return;
    let cancelled = false;
    void commands
      .listFolderEntriesCmd(pickerPath, gameId)
      .then((entries) => {
        if (!cancelled) {
          setPickerEntries(entries.filter((e) => e.is_dir));
        }
      })
      .catch(() => {
        if (!cancelled) setPickerEntries([]);
      });
    return () => {
      cancelled = true;
    };
  }, [open, pickerOpen, pickerPath, gameId]);

  const parsedSources = sourcesText
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
  const trimmedOutput = outputName.trim();
  const sourcesKey = parsedSources.join('\n');

  useEffect(() => {
    if (!open || activeTab !== 'merge' || parsedSources.length < 2 || !trimmedOutput) {
      setAutoPreviewing(false);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      setAutoPreviewing(true);
      void commands
        .previewModMerge(gameId, parsedSources, trimmedOutput, cycleKey)
        .then((result) => {
          if (!cancelled) {
            setPreview(result);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setPreview(null);
          }
          // Keep manual Preview Merge available for explicit error toast feedback.
        })
        .finally(() => {
          if (!cancelled) {
            setAutoPreviewing(false);
          }
        });
    }, 300);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, activeTab, gameId, sourcesKey, trimmedOutput, cycleKey]);

  if (!open) return null;

  const addSourcePath = (relPath: string) => {
    const normalized = relPath.replace(/\\/g, '/');
    if (parsedSources.some((s) => s.toLowerCase() === normalized.toLowerCase())) return;
    setSourcesText([...parsedSources, normalized].join('\n'));
    setPreview(null);
  };

  const removeSourcePath = (target: string) => {
    setSourcesText(parsedSources.filter((s) => s !== target).join('\n'));
    setPreview(null);
  };

  const invalidateWorkspace = async () => {
    await Promise.all([
      publishQueryScopes(queryClient, ['workspaceViewModel', 'folderStructure'], 'active'),
      publishQueryInvalidations(queryClient, [['workspaceModDiagnostics', gameId]], 'active'),
    ]);
  };

  const runAction = (action: () => Promise<void>) =>
    void runWithBusy(setBusy, action, (msg) => addToast('error', msg));

  const handlePreview = () =>
    runAction(async () => {
      const result = await commands.previewModMerge(gameId, parsedSources, outputName, cycleKey);
      setPreview(result);
    });

  const handleExecute = () =>
    runAction(async () => {
      const result = await commands.executeModMerge(
        gameId,
        parsedSources,
        outputName,
        cycleKey,
        disableSources,
      );
      setRollbackFolder(result.output_folder);
      await invalidateWorkspace();
      addToast(
        'success',
        result.deduplicated_files > 0
          ? t('settings:maintenance.mod_merger.merged_dedup', {
              folder: result.output_folder,
              count: result.deduplicated_files,
              saved: formatBytes(result.saved_bytes),
            })
          : t('settings:maintenance.mod_merger.merged', { folder: result.output_folder }),
      );
    });

  const handleRollback = () => {
    if (!rollbackFolder.trim()) return;
    runAction(async () => {
      const result = await commands.rollbackModMerge(gameId, rollbackFolder.trim());
      await invalidateWorkspace();
      addToast(
        'success',
        t('settings:maintenance.mod_merger.rolled_back', {
          count: result.restored_sources.length,
        }),
      );
      setPreview(null);
    });
  };

  const handleRepairAssets = () => {
    if (!rollbackFolder.trim()) return;
    runAction(async () => {
      const plan = await commands.previewMergedAssetRepair(gameId, rollbackFolder.trim());
      if (plan.copyable_count === 0) {
        addToast(
          'info',
          t('settings:maintenance.mod_merger.repair_none', { missing: plan.missing_count }),
        );
        return;
      }
      const res = await commands.executeMergedAssetRepair(gameId, rollbackFolder.trim());
      await invalidateWorkspace();
      addToast(
        'success',
        t('settings:maintenance.mod_merger.repair_done', {
          copied: res.copied_count,
          missing: res.missing_count,
        }),
      );
    });
  };

  const canBrowse = typeof commands.listFolderEntriesCmd === 'function';
  const parentPath = pickerPath.includes('/')
    ? pickerPath.slice(0, pickerPath.lastIndexOf('/'))
    : '';

  return (
    <AppModal
      open={open}
      size="md"
      portalTarget="body"
      disableClose={busy}
      onClose={onClose}
      title={
        <span className="flex items-center gap-2">
          <Layers size={16} className="text-primary" aria-hidden="true" />
          {t('settings:maintenance.mod_merger.title')}
        </span>
      }
      description={t('settings:maintenance.mod_merger.desc')}
    >
      <div role="tablist" className="tabs tabs-box tabs-sm mb-3 bg-base-200/50 p-0.5">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'merge'}
          className={`tab ${activeTab === 'merge' ? 'tab-active' : ''}`}
          onClick={() => setActiveTab('merge')}
        >
          {t('settings:maintenance.mod_merger.tab_merge')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'repair'}
          className={`tab ${activeTab === 'repair' ? 'tab-active' : ''}`}
          onClick={() => setActiveTab('repair')}
        >
          {t('settings:maintenance.mod_merger.tab_repair')}
        </button>
      </div>

      {activeTab === 'merge' && (
        <div role="tabpanel" className="space-y-3 text-xs">
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium text-base-content/80">
                {t('settings:maintenance.mod_merger.sources_label')} ({parsedSources.length})
              </span>
              {canBrowse && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1"
                  onClick={() => setPickerOpen((curr) => !curr)}
                >
                  <FolderPlus size={12} aria-hidden="true" />
                  {t('settings:maintenance.mod_merger.pick_folder')}
                </button>
              )}
            </div>

            {parsedSources.length > 0 && (
              <div className="flex flex-wrap gap-1">
                {parsedSources.map((src) => (
                  <span key={src} className="badge badge-outline badge-sm gap-1 text-[11px]">
                    {src}
                    <button
                      type="button"
                      aria-label={`${t('common:action.close')} ${src}`}
                      className="opacity-60 hover:opacity-100"
                      onClick={() => removeSourcePath(src)}
                    >
                      ×
                    </button>
                  </span>
                ))}
              </div>
            )}

            {pickerOpen && canBrowse && (
              <div className="max-h-40 space-y-1 overflow-y-auto rounded-lg border border-base-content/15 bg-base-200/40 p-2">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="truncate font-mono text-base-content/70">/{pickerPath}</span>
                  {pickerPath && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs h-5 min-h-0 px-1.5"
                      aria-label={t('common:action.back')}
                      title={t('common:action.back')}
                      onClick={() => setPickerPath(parentPath)}
                    >
                      <ArrowUp size={11} aria-hidden="true" />
                    </button>
                  )}
                </div>
                <ul className="space-y-0.5">
                  {pickerEntries.map((entry) => {
                    const nextPath = pickerPath ? `${pickerPath}/${entry.name}` : entry.name;
                    return (
                      <li key={nextPath} className="flex items-center justify-between gap-2">
                        <button
                          type="button"
                          className="truncate text-left font-mono hover:text-primary"
                          onClick={() => setPickerPath(nextPath)}
                        >
                          {entry.name}/
                        </button>
                        <button
                          type="button"
                          className="btn btn-ghost btn-xs h-5 min-h-0 px-1.5"
                          onClick={() => addSourcePath(nextPath)}
                        >
                          +
                        </button>
                      </li>
                    );
                  })}
                </ul>
              </div>
            )}

            <textarea
              className="textarea textarea-bordered textarea-sm w-full"
              rows={3}
              placeholder={t('settings:maintenance.mod_merger.sources_placeholder')}
              value={sourcesText}
              onChange={(e) => {
                setSourcesText(e.target.value);
                setPreview(null);
              }}
            />
          </div>

          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <label className="block space-y-1">
              <span className="font-medium text-base-content/80">
                {t('settings:maintenance.mod_merger.output_label')}
              </span>
              <input
                type="text"
                className="input input-bordered input-sm w-full"
                placeholder={t('settings:maintenance.mod_merger.output_placeholder')}
                value={outputName}
                onChange={(e) => {
                  setOutputName(e.target.value);
                  setPreview(null);
                }}
              />
            </label>
            <label className="block space-y-1">
              <span className="font-medium text-base-content/80">
                {t('settings:maintenance.mod_merger.cycle_key_label')}
              </span>
              <input
                type="text"
                className="input input-bordered input-sm w-full font-mono"
                placeholder="F8"
                value={cycleKey}
                onChange={(e) => {
                  setCycleKey(e.target.value);
                  setPreview(null);
                }}
              />
            </label>
          </div>

          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              className="checkbox checkbox-xs"
              checked={disableSources}
              onChange={(e) => setDisableSources(e.target.checked)}
            />
            <span>{t('settings:maintenance.mod_merger.disable_sources')}</span>
          </label>

          {disableSources && (
            <div role="note" className="alert alert-warning py-1.5 text-xs">
              <AlertTriangle size={14} className="shrink-0" aria-hidden="true" />
              <span>{t('settings:maintenance.mod_merger.disable_sources_hint')}</span>
            </div>
          )}

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              className="btn btn-sm btn-outline"
              disabled={busy || parsedSources.length < 2 || !outputName.trim()}
              onClick={() => void handlePreview()}
            >
              {t('settings:maintenance.mod_merger.preview')}
            </button>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={busy || !preview}
              onClick={() => void handleExecute()}
            >
              {t('settings:maintenance.mod_merger.execute')}
            </button>
            {autoPreviewing && (
              <span className="text-[11px] text-base-content/60">
                {t('settings:maintenance.mod_merger.auto_preview_pending')}
              </span>
            )}
          </div>

          {preview && (
            <div className="space-y-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5">
              {preview.shared_hashes.length > 0 && (
                <p className="text-base-content/75">
                  {t('settings:maintenance.mod_merger.shared_hashes', {
                    count: preview.shared_hashes.length,
                  })}
                </p>
              )}
              {preview.warnings.length > 0 && (
                <ul className="list-disc space-y-0.5 pl-4 text-warning">
                  {preview.warnings.map((w) => (
                    <li key={w}>{w}</li>
                  ))}
                </ul>
              )}
              <details className="rounded border border-base-content/10 bg-base-100/70 px-2 py-1">
                <summary className="cursor-pointer select-none text-[11px] font-medium text-base-content/70">
                  {t('settings:maintenance.mod_merger.show_ini_preview')}
                </summary>
                <pre className="mt-1 max-h-40 overflow-auto rounded bg-base-100 p-2 font-mono">
                  {preview.preview_ini}
                </pre>
              </details>
            </div>
          )}
        </div>
      )}

      {activeTab === 'repair' && (
        <div role="tabpanel" className="space-y-3 text-xs">
          <label className="block space-y-1">
            <span className="font-medium text-base-content/80">
              {t('settings:maintenance.mod_merger.target_merged_label')}
            </span>
            <input
              type="text"
              className="input input-bordered input-sm w-full font-mono"
              placeholder={t('settings:maintenance.mod_merger.target_merged_placeholder')}
              value={rollbackFolder}
              onChange={(e) => setRollbackFolder(e.target.value)}
            />
          </label>

          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <div className="flex flex-col justify-between gap-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5">
              <p className="text-[11px] text-base-content/70">
                {t('settings:maintenance.mod_merger.repair_desc')}
              </p>
              <button
                type="button"
                className="btn btn-sm btn-outline"
                disabled={busy || !rollbackFolder.trim()}
                onClick={() => void handleRepairAssets()}
              >
                {t('settings:maintenance.mod_merger.repair_assets')}
              </button>
            </div>
            <div className="flex flex-col justify-between gap-2 rounded-lg border border-warning/30 bg-warning/5 p-2.5">
              <p className="text-[11px] text-base-content/70">
                {t('settings:maintenance.mod_merger.rollback_desc')}
              </p>
              <button
                type="button"
                className="btn btn-sm btn-warning btn-outline"
                disabled={busy || !rollbackFolder.trim()}
                onClick={() => void handleRollback()}
              >
                {t('settings:maintenance.mod_merger.rollback')}
              </button>
            </div>
          </div>
        </div>
      )}
    </AppModal>
  );
}
