import { useTranslation } from 'react-i18next';
import type { IniRepairPreviewDto, NamespaceRenamePreviewDto } from '@/shared/api/tauri/bindings';

interface IniQuickFixPreviewProps {
  renamePreview: { filePath: string; data: NamespaceRenamePreviewDto } | null;
  repairPreview: { filePath: string; data: IniRepairPreviewDto } | null;
  busyKeys: ReadonlySet<string>;
  onCancelRename: () => void;
  onApplyRename: () => void;
  onCancelRepair: () => void;
  onApplyRepair: () => void;
  onRestoreRepair: () => void;
}

export function IniQuickFixPreview({
  renamePreview,
  repairPreview,
  busyKeys,
  onCancelRename,
  onApplyRename,
  onCancelRepair,
  onApplyRepair,
  onRestoreRepair,
}: IniQuickFixPreviewProps) {
  const { t } = useTranslation(['settings']);

  return (
    <>
      {renamePreview && (
        <div className="space-y-2 rounded-lg border border-warning/40 bg-warning/10 p-3 text-xs">
          <p className="font-semibold text-base-content">
            {t('settings:maintenance.mod_diagnostics.rename_namespace_title', {
              old: renamePreview.data.old_namespace,
              new: renamePreview.data.new_namespace,
            })}
          </p>
          <ul className="max-h-36 space-y-1 overflow-y-auto font-mono text-[11px] text-base-content/80">
            {renamePreview.data.files.map((file) => (
              <li key={file.relative_path}>
                <div className="font-semibold">{file.relative_path}</div>
                {file.sample_diff.map((line) => (
                  <div key={`${file.relative_path}:${line}`}>{line}</div>
                ))}
              </li>
            ))}
          </ul>
          <div className="flex justify-end gap-2">
            <button type="button" className="btn btn-ghost btn-xs" onClick={onCancelRename}>
              {t('settings:maintenance.mod_diagnostics.cancel')}
            </button>
            <button
              type="button"
              className="btn btn-warning btn-xs"
              disabled={busyKeys.has(`apply-rename:${renamePreview.filePath}`)}
              onClick={onApplyRename}
            >
              {t('settings:maintenance.mod_diagnostics.rename_namespace_confirm')}
            </button>
          </div>
        </div>
      )}

      {repairPreview && (
        <div className="space-y-2 rounded-lg border border-info/40 bg-info/10 p-3 text-xs">
          <p className="font-semibold text-base-content">
            {t('settings:maintenance.mod_diagnostics.repair_ini_title', {
              path: repairPreview.filePath,
              count: repairPreview.data.fix_count,
            })}
          </p>
          {repairPreview.data.sample_diff.length > 0 && (
            <ul className="max-h-36 space-y-0.5 overflow-y-auto font-mono text-[11px] text-base-content/80">
              {repairPreview.data.sample_diff.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <button type="button" className="btn btn-ghost btn-xs" onClick={onCancelRepair}>
              {t('settings:maintenance.mod_diagnostics.cancel')}
            </button>
            {repairPreview.data.has_backup && (
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyKeys.has(`restore-repair:${repairPreview.filePath}`)}
                onClick={onRestoreRepair}
              >
                {t('settings:maintenance.mod_diagnostics.restore_backup')}
              </button>
            )}
            {repairPreview.data.fix_count > 0 && (
              <button
                type="button"
                className="btn btn-info btn-xs"
                disabled={busyKeys.has(`apply-repair:${repairPreview.filePath}`)}
                onClick={onApplyRepair}
              >
                {t('settings:maintenance.mod_diagnostics.repair_ini_confirm')}
              </button>
            )}
          </div>
        </div>
      )}
    </>
  );
}
