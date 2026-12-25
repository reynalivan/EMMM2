import { RotateCcw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { IniBackupEntry } from '../../../../shared/api/tauri/bindings';
import type { ActiveIniBackupDiff } from './useIniBackups';

interface IniBackupDiffModalProps {
  activeDiff: ActiveIniBackupDiff;
  restoringGen: number | null;
  onClose: () => void;
  onRestore: (fileName: string, entry: IniBackupEntry, expectedLiveHash: string | null) => void;
}

export function IniBackupDiffModal({
  activeDiff,
  restoringGen,
  onClose,
  onRestore,
}: IniBackupDiffModalProps) {
  const { t } = useTranslation(['preview']);

  return (
    <div
      className="fixed inset-0 z-[var(--workspace-layer-modal)] flex items-center justify-center bg-overlay-mask p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      data-testid="ini-backup-diff-modal"
    >
      <div className="flex max-h-[85vh] w-full max-w-3xl flex-col rounded-xl border border-base-content/15 bg-base-100 shadow-lg">
        <div className="flex items-center justify-between gap-2 border-b border-base-content/10 px-4 py-3">
          <h4 className="truncate text-sm font-semibold text-base-content">
            {t('preview:ini_editor.backup_diff_title', { name: activeDiff.diff.backup_name })}
          </h4>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            aria-label={t('preview:actions.close')}
            onClick={onClose}
          >
            <X size={14} />
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-auto p-3 font-mono text-[11px] leading-relaxed">
          {activeDiff.diff.truncated && (
            <div className="mb-2 rounded border border-warning/30 bg-warning/10 px-2.5 py-1.5 font-sans text-xs text-warning">
              {t('preview:ini_editor.backup_diff_truncated')}
            </div>
          )}
          {activeDiff.diff.lines.every((line) => line.kind === 'same') ? (
            <div className="py-6 text-center font-sans text-xs text-base-content/60">
              {t('preview:ini_editor.backup_diff_no_changes')}
            </div>
          ) : (
            <div className="overflow-x-auto rounded border border-base-content/10 bg-base-200/40">
              {activeDiff.diff.lines.map((line, index) => {
                const rowClass =
                  line.kind === 'added'
                    ? 'bg-success/15 text-success'
                    : line.kind === 'removed'
                      ? 'bg-error/15 text-error'
                      : 'text-base-content/75';
                const marker = line.kind === 'added' ? '+' : line.kind === 'removed' ? '-' : ' ';
                return (
                  <div key={index} className={`flex whitespace-pre px-2 py-0.5 ${rowClass}`}>
                    <span className="w-9 shrink-0 select-none text-right opacity-50 tabular-nums">
                      {line.line_no_live ?? ''}
                    </span>
                    <span className="w-9 shrink-0 select-none pr-2 text-right opacity-50 tabular-nums">
                      {line.line_no_backup ?? ''}
                    </span>
                    <span className="w-4 shrink-0 select-none">{marker}</span>
                    <span>{line.content}</span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
        <div className="flex items-center justify-end gap-2 border-t border-base-content/10 px-4 py-3">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            {t('preview:actions.close')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm gap-1"
            disabled={restoringGen !== null}
            onClick={() =>
              onRestore(activeDiff.fileName, activeDiff.entry, activeDiff.diff.live_hash)
            }
          >
            <RotateCcw size={13} />
            {t('preview:ini_editor.backup_diff_restore_confirm')}
          </button>
        </div>
      </div>
    </div>
  );
}
