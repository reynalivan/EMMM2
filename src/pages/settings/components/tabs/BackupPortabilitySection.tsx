import { useCallback, useEffect, useRef, useState } from 'react';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Archive, History, Image, RefreshCw, Upload } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import {
  commands,
  type GamePathRemapDto,
  type PreviewBackupSummaryDto,
  type ProfileBackupPreviewDto,
  type ProfileBundleSelectionDto,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useDailySnapshotRecovery } from '@/shared/lib/hooks/useDailySnapshotRecovery';
import { queryClient } from '@/shared/lib/queryClient';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsRow } from '../SettingsLayout';
import {
  ExportProfileModal,
  ImportProfileModal,
  type ProfileApplyFlags,
} from './ProfileBackupModals';

/**
 * Backup snapshots, selective `.emmm-profile.json.gz` profile portability with
 * guided path remapping, and secret-free support bundle export.
 * Uses the shared `queryClient` singleton so sibling tests rendering MaintenanceTab
 * without a `QueryClientProvider` remain isolated.
 */
export function BackupPortabilitySection() {
  const { t } = useTranslation(['settings', 'common']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const addToast = useToastStore((state) => state.addToast);

  const handleSnapshotError = useCallback(
    (message: string) => addToast('error', message),
    [addToast],
  );
  const {
    snapshots,
    isLoadingSnapshots,
    restoringFilename: restoringFile,
    pendingRestoreFile,
    loadSnapshots,
    restoreSnapshot,
    scheduleRestore,
    cancelScheduledRestore,
  } = useDailySnapshotRecovery({ loadPendingOnMount: true, onError: handleSnapshotError });
  const [includePreviewBackup, setIncludePreviewBackup] = useState(false);
  const [isExportingProfile, setIsExportingProfile] = useState(false);
  const [isImportingProfile, setIsImportingProfile] = useState(false);

  const [previewBackups, setPreviewBackups] = useState<PreviewBackupSummaryDto[] | null>(null);
  const [isLoadingPreviewBackups, setIsLoadingPreviewBackups] = useState(false);
  const [isCreatingPreviewBackup, setIsCreatingPreviewBackup] = useState(false);
  const [restoringPreviewFilename, setRestoringPreviewFilename] = useState<string | null>(null);
  const [previewBackupsError, setPreviewBackupsError] = useState<string | null>(null);
  const [pendingPreviewRestore, setPendingPreviewRestore] =
    useState<PreviewBackupSummaryDto | null>(null);
  const previewBackupReqSeqRef = useRef(0);

  const [exportSelection, setExportSelection] = useState<ProfileBundleSelectionDto>({
    include_settings: true,
    include_games: true,
    include_collections: true,
    include_gb_links: true,
  });

  const [importSourcePath, setImportSourcePath] = useState<string | null>(null);
  const [importPreview, setImportPreview] = useState<ProfileBackupPreviewDto | null>(null);
  const [applyFlags, setApplyFlags] = useState<ProfileApplyFlags>({
    apply_settings: true,
    apply_games: true,
    apply_collections: true,
    replace_existing_collections: false,
    apply_gb_links: true,
  });
  const [remaps, setRemaps] = useState<Record<string, GamePathRemapDto>>({});

  const exportModalRef = useRef<HTMLDialogElement>(null);
  const importModalRef = useRef<HTMLDialogElement>(null);

  const invalidateWorkspaceAfterRestore = async () => {
    await publishQueryScopes(
      queryClient,
      ['settings', 'collections', 'workspaceViewModel', 'objectRows', 'objectCounts', 'dashboard'],
      'all',
    );
  };

  const loadPreviewBackups = useCallback(async (gameId: string) => {
    const reqSeq = ++previewBackupReqSeqRef.current;
    setIsLoadingPreviewBackups(true);
    setPreviewBackupsError(null);
    try {
      const list = await commands.listPreviewMetadataBackups(gameId);
      if (reqSeq !== previewBackupReqSeqRef.current) return;
      setPreviewBackups(Array.isArray(list) ? list : []);
    } catch (error) {
      if (reqSeq !== previewBackupReqSeqRef.current) return;
      setPreviewBackupsError(formatAppError(error));
    } finally {
      if (reqSeq === previewBackupReqSeqRef.current) {
        setIsLoadingPreviewBackups(false);
      }
    }
  }, []);

  useEffect(() => {
    previewBackupReqSeqRef.current += 1;
    setPreviewBackups(null);
    setPreviewBackupsError(null);
    setPendingPreviewRestore(null);
    setIsLoadingPreviewBackups(false);
    setIsCreatingPreviewBackup(false);
    setRestoringPreviewFilename(null);
    if (activeGameId) {
      void loadPreviewBackups(activeGameId);
    }
  }, [activeGameId, loadPreviewBackups]);

  const handleCreatePreviewBackup = async () => {
    if (!activeGameId || isCreatingPreviewBackup) return;
    setIsCreatingPreviewBackup(true);
    try {
      const summary = await commands.createPreviewMetadataBackup(activeGameId);
      addToast(
        'success',
        t('settings:preview_backup.created', {
          count: summary.file_count,
          size: formatBytes(summary.archive_bytes),
        }),
      );
      await loadPreviewBackups(activeGameId);
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setIsCreatingPreviewBackup(false);
    }
  };

  const handleConfirmRestorePreviewBackup = async () => {
    const target = pendingPreviewRestore;
    setPendingPreviewRestore(null);
    if (!activeGameId || !target) return;
    setRestoringPreviewFilename(target.filename);
    try {
      const report = await commands.restorePreviewMetadataBackup(activeGameId, target.filename);
      addToast(
        'success',
        t('settings:preview_backup.restored', {
          restored: report.restored_count,
          skipped: report.skipped_missing.length + report.skipped_invalid.length,
        }),
      );
      await invalidateWorkspaceAfterRestore();
      await loadPreviewBackups(activeGameId);
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setRestoringPreviewFilename(null);
    }
  };

  const handleLoadSnapshots = async () => {
    await loadSnapshots();
  };

  const handleRestoreSnapshot = async (filename: string) => {
    const ok = await restoreSnapshot(filename);
    if (ok) {
      await invalidateWorkspaceAfterRestore();
      addToast(
        'success',
        t('settings:maintenance.backup.restore_success', {
          filename,
          defaultValue: `Restored daily snapshot ${filename}.`,
        }),
      );
    }
  };

  const handleScheduleRestoreSnapshot = async (filename: string) => {
    const scheduled = await scheduleRestore(filename);
    if (scheduled) {
      addToast(
        'info',
        t('settings:maintenance.backup.restore_scheduled', {
          filename: scheduled,
          defaultValue: `Scheduled ${scheduled} to restore on next restart.`,
        }),
      );
    }
  };

  const handleCancelScheduledRestore = async () => {
    const ok = await cancelScheduledRestore();
    if (ok) {
      addToast(
        'info',
        t('settings:maintenance.backup.restore_canceled', 'Scheduled restore canceled.'),
      );
    }
  };

  const handleExportProfile = async () => {
    setIsExportingProfile(true);
    try {
      const destPath = await save({
        defaultPath: 'emmm-profile.emmm-profile.json.gz',
        filters: [{ name: 'EMMM Profile Bundle', extensions: ['gz', 'json.gz'] }],
      });
      if (!destPath) return;
      const saved = await commands.exportProfileBackupCmd(destPath, exportSelection);
      if (
        includePreviewBackup &&
        activeGameId &&
        typeof commands.createPreviewMetadataBackup === 'function'
      ) {
        await commands.createPreviewMetadataBackup(activeGameId);
        await loadPreviewBackups(activeGameId);
      }
      exportModalRef.current?.close();
      addToast(
        'success',
        t('settings:maintenance.backup.profile_exported', {
          path: saved,
          defaultValue: `Exported profile bundle to ${saved}`,
        }),
      );
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setIsExportingProfile(false);
    }
  };

  const handlePickImportProfile = async () => {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: t('settings:maintenance.backup.pick_import_title', 'Select EMMM Profile Bundle'),
        filters: [{ name: 'EMMM Profile Bundle', extensions: ['gz', 'json'] }],
      });
      if (!selected || typeof selected !== 'string') return;
      const preview = await commands.previewProfileBackupCmd(selected);
      const initialRemaps: Record<string, GamePathRemapDto> = {};
      for (const unmapped of preview.unmapped_games) {
        initialRemaps[unmapped.game_id] = {
          game_id: unmapped.game_id,
          path: unmapped.exported_path,
          mod_path: unmapped.exported_mod_path ?? '',
        };
      }
      setImportSourcePath(selected);
      setImportPreview(preview);
      setRemaps(initialRemaps);
      importModalRef.current?.showModal();
    } catch (error) {
      addToast('error', formatAppError(error));
    }
  };

  const handleApplyImportProfile = async () => {
    if (!importSourcePath || !importPreview) return;
    setIsImportingProfile(true);
    try {
      await commands.applyProfileBackupCmd({
        source_path: importSourcePath,
        ...applyFlags,
        remaps: Object.values(remaps).filter(
          (entry) => entry.path.trim().length > 0 && entry.mod_path.trim().length > 0,
        ),
      });
      importModalRef.current?.close();
      await invalidateWorkspaceAfterRestore();
      addToast(
        'success',
        t('settings:maintenance.backup.profile_imported', 'Profile bundle imported cleanly.'),
      );
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setIsImportingProfile(false);
    }
  };

  const pickRemapDir = async (gameId: string, field: 'path' | 'mod_path') => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (!selected || typeof selected !== 'string') return;
      setRemaps((prev) => ({
        ...prev,
        [gameId]: {
          ...(prev[gameId] ?? { game_id: gameId, path: '', mod_path: '' }),
          [field]: selected,
        },
      }));
    } catch {
      // Ignore canceled picker
    }
  };

  return (
    <>
      <div className="space-y-0">
        <SettingsRow
          className="pt-0 pb-3"
          label={t('settings:maintenance.backup.snapshots_label', 'Daily snapshots')}
          description={t(
            'settings:maintenance.backup.snapshots_desc',
            'Compressed automatic snapshots of settings, games, collections, and GameBanana links (30-day retention).',
          )}
          control={
            <button
              type="button"
              className="btn btn-outline btn-sm gap-1.5"
              disabled={isLoadingSnapshots || restoringFile !== null}
              onClick={() => void handleLoadSnapshots()}
            >
              {isLoadingSnapshots ? (
                <RefreshCw size={14} className="animate-spin" />
              ) : (
                <History size={14} />
              )}
              {t('settings:maintenance.backup.view_snapshots', 'View snapshots')}
            </button>
          }
        />

        {pendingRestoreFile && (
          <div
            role="status"
            className="mb-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/35 bg-warning/10 px-3 py-2 text-xs"
          >
            <span className="min-w-0 flex-1 truncate">
              {t('settings:maintenance.backup.restore_pending_banner', {
                filename: pendingRestoreFile,
                defaultValue: `Scheduled to restore ${pendingRestoreFile} on next restart.`,
              })}
            </span>
            <button
              type="button"
              className="btn btn-xs btn-ghost border border-warning/40"
              disabled={restoringFile !== null}
              onClick={() => void handleCancelScheduledRestore()}
            >
              {t('settings:maintenance.backup.restore_cancel', 'Cancel')}
            </button>
          </div>
        )}

        {snapshots !== null && (
          <div className="mb-3 rounded-lg border border-base-300/70 bg-base-200/30 p-2.5 text-xs">
            {snapshots.length === 0 ? (
              <p className="text-base-content/60">
                {t('settings:maintenance.backup.no_snapshots', 'No daily snapshots found yet.')}
              </p>
            ) : (
              <ul className="max-h-48 space-y-1.5 overflow-y-auto">
                {snapshots.map((snap) => (
                  <li
                    key={snap.filename}
                    className="flex flex-wrap items-center justify-between gap-2 rounded px-2 py-1 hover:bg-base-200/70"
                  >
                    <div className="min-w-0 flex-1">
                      <p className="truncate font-mono font-medium">{snap.filename}</p>
                      <p className="text-base-content/60">
                        {t('settings:maintenance.backup.snapshot_summary', {
                          date: snap.created_at_utc,
                          games: snap.game_count,
                          collections: snap.collection_count,
                          size: formatBytes(snap.size_bytes),
                        })}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <button
                        type="button"
                        className={`btn btn-xs ${
                          pendingRestoreFile === snap.filename
                            ? 'btn-info btn-outline'
                            : 'btn-ghost border border-base-300'
                        }`}
                        disabled={restoringFile !== null || pendingRestoreFile === snap.filename}
                        title={t(
                          'settings:maintenance.backup.restore_on_restart_hint',
                          'Verify and restore this snapshot cleanly before startup loads settings',
                        )}
                        onClick={() => void handleScheduleRestoreSnapshot(snap.filename)}
                      >
                        {pendingRestoreFile === snap.filename
                          ? t('settings:maintenance.backup.restore_scheduled_badge', 'Scheduled')
                          : t('settings:maintenance.backup.restore_on_restart', 'On restart')}
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-warning"
                        disabled={restoringFile !== null}
                        onClick={() => void handleRestoreSnapshot(snap.filename)}
                      >
                        {restoringFile === snap.filename
                          ? t('common:status.loading')
                          : t('common:actions.restore', 'Restore')}
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}

        <div className="border-t border-base-300/70 pt-2">
          <SettingsRow
            className={activeGameId ? 'pb-3' : 'pb-0'}
            label={t('settings:preview_backup.title', 'Preview & Metadata Backups')}
            description={t(
              'settings:preview_backup.desc',
              'Rotating 3-generation backups stored safely in app data (never inside Mods/).',
            )}
            control={
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-1.5"
                  disabled={
                    !activeGameId || isLoadingPreviewBackups || restoringPreviewFilename !== null
                  }
                  onClick={() => activeGameId && void loadPreviewBackups(activeGameId)}
                >
                  <RefreshCw
                    size={14}
                    className={isLoadingPreviewBackups ? 'animate-spin' : undefined}
                  />
                  {t('common:action.refresh', 'Refresh')}
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-1.5"
                  disabled={
                    !activeGameId || isCreatingPreviewBackup || restoringPreviewFilename !== null
                  }
                  onClick={() => void handleCreatePreviewBackup()}
                >
                  <Image size={14} />
                  {t('settings:preview_backup.create_btn', 'Create Backup')}
                </button>
              </div>
            }
          />

          {activeGameId && previewBackupsError && (
            <div
              role="alert"
              className="mb-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-error/35 bg-error/10 px-3 py-2 text-xs text-error"
            >
              <span className="min-w-0 flex-1 break-words">{previewBackupsError}</span>
              <button
                type="button"
                className="btn btn-xs btn-ghost border border-error/40"
                disabled={isLoadingPreviewBackups}
                onClick={() => void loadPreviewBackups(activeGameId)}
              >
                {t('common:actions.retry', 'Retry')}
              </button>
            </div>
          )}

          {activeGameId && previewBackups !== null && (
            <div className="mb-3 rounded-lg border border-base-300/70 bg-base-200/30 p-2.5 text-xs">
              {previewBackups.length === 0 ? (
                <p className="text-base-content/60">
                  {t(
                    'settings:preview_backup.empty',
                    'No preview/metadata backups for this game yet.',
                  )}
                </p>
              ) : (
                <ul className="max-h-48 space-y-1.5 overflow-y-auto">
                  {previewBackups.map((backup) => (
                    <li
                      key={backup.filename}
                      className="flex flex-wrap items-center justify-between gap-2 rounded px-2 py-1 hover:bg-base-200/70"
                    >
                      <div className="min-w-0 flex-1">
                        <p className="truncate font-mono font-medium">{backup.filename}</p>
                        <p className="text-base-content/60">
                          {t('settings:preview_backup.item_meta', {
                            count: backup.file_count,
                            size: formatBytes(backup.archive_bytes),
                            date: backup.created_at_utc,
                          })}
                        </p>
                      </div>
                      <button
                        type="button"
                        className="btn btn-xs btn-warning shrink-0"
                        disabled={restoringPreviewFilename !== null || isCreatingPreviewBackup}
                        onClick={() => setPendingPreviewRestore(backup)}
                      >
                        {restoringPreviewFilename === backup.filename
                          ? t('common:status.loading')
                          : t('settings:preview_backup.restore_btn', 'Restore')}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </div>

        <div className="border-t border-base-300/70 pt-2">
          <SettingsRow
            className="pb-0"
            label={t('settings:maintenance.backup.profile_label', 'Portable profile bundle')}
            description={t(
              'settings:maintenance.backup.profile_desc',
              'Export or import settings, games, Collections, and GameBanana links. API tokens and PINs are never exported.',
            )}
            control={
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-1.5"
                  onClick={() => exportModalRef.current?.showModal()}
                >
                  <Archive size={14} />
                  {t('settings:maintenance.backup.export_profile', 'Export Profile')}
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-1.5"
                  disabled={isImportingProfile}
                  onClick={() => void handlePickImportProfile()}
                >
                  <Upload size={14} />
                  {t('settings:maintenance.backup.import_profile', 'Import Profile')}
                </button>
              </div>
            }
          />
        </div>
      </div>

      <ExportProfileModal
        dialogRef={exportModalRef}
        exportSelection={exportSelection}
        setExportSelection={setExportSelection}
        includePreviewBackup={includePreviewBackup}
        onToggleIncludePreviewBackup={setIncludePreviewBackup}
        hasActiveGame={Boolean(activeGameId)}
        isExportingProfile={isExportingProfile}
        onExport={() => void handleExportProfile()}
      />

      <ImportProfileModal
        dialogRef={importModalRef}
        importPreview={importPreview}
        applyFlags={applyFlags}
        setApplyFlags={setApplyFlags}
        remaps={remaps}
        setRemaps={setRemaps}
        isImportingProfile={isImportingProfile}
        onPickRemapDir={(gameId, field) => void pickRemapDir(gameId, field)}
        onApply={() => void handleApplyImportProfile()}
      />

      <ConfirmDialog
        open={pendingPreviewRestore !== null}
        title={t(
          'settings:preview_backup.confirm_restore_title',
          'Restore preview & metadata backup?',
        )}
        message={
          pendingPreviewRestore
            ? t('settings:preview_backup.confirm_restore_body', {
                filename: pendingPreviewRestore.filename,
                count: pendingPreviewRestore.file_count,
                date: pendingPreviewRestore.created_at_utc,
              })
            : ''
        }
        confirmLabel={t('settings:preview_backup.confirm_restore_btn', 'Restore Backup')}
        onCancel={() => setPendingPreviewRestore(null)}
        onConfirm={() => void handleConfirmRestorePreviewBackup()}
      />
    </>
  );
}
