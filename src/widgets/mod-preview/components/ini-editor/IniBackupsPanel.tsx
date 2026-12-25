import { FileDiff, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { IniBackupEntry } from '../../../../shared/api/tauri/bindings';
import { formatBytes } from '../../../../shared/lib/utils/formatters';

interface IniBackupsPanelProps {
  fileName: string;
  entries: IniBackupEntry[];
  isLoading: boolean;
  diffingGen: number | null;
  restoringGen: number | null;
  onOpenDiff: (fileName: string, entry: IniBackupEntry) => void;
  onRestore: (fileName: string, entry: IniBackupEntry) => void;
}

export function IniBackupsPanel({
  fileName,
  entries,
  isLoading,
  diffingGen,
  restoringGen,
  onOpenDiff,
  onRestore,
}: IniBackupsPanelProps) {
  const { t } = useTranslation(['preview', 'common']);

  return (
    <div
      data-testid="ini-backups-panel"
      className="border-t border-base-content/10 bg-base-200/25 px-3 py-2 text-xs"
    >
      <div className="mb-1.5 font-semibold text-base-content/80">
        {t('preview:ini_editor.backups_title')}
      </div>
      {isLoading ? (
        <div className="text-base-content/60">{t('common:status.loading')}</div>
      ) : entries.length === 0 ? (
        <div className="text-base-content/60">{t('preview:ini_editor.backups_empty')}</div>
      ) : (
        <ul className="space-y-2">
          {entries.map((entry) => (
            <li
              key={entry.backup_name}
              className="rounded border border-base-content/10 bg-base-100/70 p-2"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="truncate font-mono text-[11px] font-medium">
                  {entry.backup_name}
                </span>
                <div className="flex shrink-0 items-center gap-2">
                  <span className="text-[11px] text-base-content/55 tabular-nums">
                    {formatBytes(entry.size_bytes)}
                  </span>
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs gap-1"
                    disabled={diffingGen !== null || restoringGen !== null}
                    onClick={() => onOpenDiff(fileName, entry)}
                  >
                    <FileDiff size={11} />
                    {t('preview:ini_editor.backup_diff')}
                  </button>
                  <button
                    type="button"
                    className="btn btn-primary btn-xs gap-1"
                    disabled={restoringGen !== null}
                    onClick={() => onRestore(fileName, entry)}
                  >
                    <RotateCcw size={11} />
                    {restoringGen === entry.generation
                      ? t('preview:ini_editor.backup_restoring')
                      : t('preview:ini_editor.backup_restore')}
                  </button>
                </div>
              </div>
              {entry.diff_preview && (
                <pre className="mt-1.5 max-h-24 overflow-auto rounded bg-base-200/70 p-1.5 font-mono text-[10px] leading-tight text-base-content/75">
                  {entry.diff_preview}
                </pre>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
