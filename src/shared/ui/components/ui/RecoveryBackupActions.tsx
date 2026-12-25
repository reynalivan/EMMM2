import { useCallback, useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { Download, History } from 'lucide-react';
import { commands } from '@/shared/api/tauri/bindings';
import i18n from '@/shared/i18n/config';
import { formatAppError } from '@/shared/lib/appError';
import { useDailySnapshotRecovery } from '@/shared/lib/hooks/useDailySnapshotRecovery';
import { formatBytes } from '@/shared/lib/utils/formatters';

interface RecoveryBackupActionsProps {
  disabled?: boolean;
  onRestored?: () => void;
}

/**
 * Shared startup-recovery and crash-fallback actions backed by daily compressed
 * snapshots and redacted diagnostic bundles. Uses `i18n.t` directly so it remains
 * safe even when rendered above router/provider boundaries.
 */
export function RecoveryBackupActions({
  disabled = false,
  onRestored,
}: RecoveryBackupActionsProps) {
  const [isExportingBundle, setIsExportingBundle] = useState(false);
  const [statusMessage, setStatusMessage] = useState<{
    kind: 'info' | 'error';
    text: string;
  } | null>(null);
  const handleSnapshotError = useCallback(
    (text: string) => setStatusMessage({ kind: 'error', text }),
    [],
  );
  const { snapshots, isLoadingSnapshots, restoringFilename, loadSnapshots, restoreSnapshot } =
    useDailySnapshotRecovery({ onError: handleSnapshotError });

  const busy = disabled || isLoadingSnapshots || restoringFilename !== null || isExportingBundle;

  const handleLoadSnapshots = async () => {
    setStatusMessage(null);
    const list = await loadSnapshots();
    if (list && list.length === 0) {
      setStatusMessage({
        kind: 'info',
        text: i18n.t('common:startup_recovery.no_snapshots', {
          defaultValue: 'No automatic daily snapshots were found on disk.',
        }),
      });
    }
  };

  const handleRestoreSnapshot = async (filename: string) => {
    setStatusMessage(null);
    const restored = await restoreSnapshot(filename);
    if (restored) {
      setStatusMessage({
        kind: 'info',
        text: i18n.t('common:startup_recovery.snapshot_restored', {
          defaultValue: 'Snapshot restored. Reloading workspace...',
        }),
      });
      onRestored?.();
    }
  };

  const handleExportBundle = async () => {
    setIsExportingBundle(true);
    setStatusMessage(null);
    try {
      const destPath = await save({
        defaultPath: 'emmm-support-bundle.zip',
        filters: [{ name: 'ZIP Archive', extensions: ['zip'] }],
      });
      if (!destPath) return;
      const saved = await commands.exportDiagnosticBundleCmd(destPath);
      setStatusMessage({
        kind: 'info',
        text: i18n.t('common:startup_recovery.bundle_exported', {
          path: saved,
          defaultValue: `Support bundle saved to ${saved}`,
        }),
      });
    } catch (error) {
      setStatusMessage({ kind: 'error', text: formatAppError(error) });
    } finally {
      setIsExportingBundle(false);
    }
  };

  return (
    <div className="mt-4 space-y-3 border-t border-base-content/10 pt-3">
      <div className="flex flex-wrap justify-end gap-2">
        <button
          type="button"
          className="btn btn-outline btn-sm gap-1.5"
          disabled={busy}
          onClick={() => void handleExportBundle()}
        >
          <Download size={14} aria-hidden="true" />
          {i18n.t('common:startup_recovery.export_bundle', {
            defaultValue: 'Export Support Bundle',
          })}
        </button>
        <button
          type="button"
          className="btn btn-outline btn-info btn-sm gap-1.5"
          disabled={busy}
          onClick={() => void handleLoadSnapshots()}
        >
          <History size={14} aria-hidden="true" />
          {i18n.t('common:startup_recovery.restore_snapshot', {
            defaultValue: 'Restore Daily Snapshot',
          })}
        </button>
      </div>

      {snapshots && snapshots.length > 0 && (
        <ul className="max-h-44 space-y-1.5 overflow-y-auto rounded-lg border border-base-content/15 bg-base-100/70 p-2 text-left text-xs">
          {snapshots.map((snap) => (
            <li
              key={snap.filename}
              className="flex items-center justify-between gap-2 rounded-md px-2 py-1.5 hover:bg-base-200/70"
            >
              <div className="min-w-0 flex-1">
                <p className="truncate font-mono font-medium">{snap.filename}</p>
                <p className="text-base-content/65">
                  {i18n.t('common:startup_recovery.snapshot_meta', {
                    date: snap.created_at_utc,
                    games: snap.game_count,
                    collections: snap.collection_count,
                    size: formatBytes(snap.size_bytes),
                  })}
                </p>
              </div>
              <button
                type="button"
                className="btn btn-xs btn-primary shrink-0"
                disabled={busy}
                onClick={() => void handleRestoreSnapshot(snap.filename)}
              >
                {restoringFilename === snap.filename
                  ? i18n.t('common:status.loading', { defaultValue: 'Loading...' })
                  : i18n.t('common:actions.restore', { defaultValue: 'Restore' })}
              </button>
            </li>
          ))}
        </ul>
      )}

      {statusMessage && (
        <p
          role="status"
          className={`text-xs break-words ${
            statusMessage.kind === 'error' ? 'text-error' : 'text-info'
          }`}
        >
          {statusMessage.text}
        </p>
      )}
    </div>
  );
}
