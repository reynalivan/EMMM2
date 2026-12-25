import { FileCode2, Folder, FolderOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ModThumbnail } from '@/entities/mod';
import type { ConflictModSet, ConflictDecisions } from './conflictResolution';
import { formatWindowsPath } from '@/shared/lib/windowsPath';

interface ConflictGroupCardProps {
  gameId?: string;
  modsRoot?: string | null;
  conflictSet: ConflictModSet;
  decisions: ConflictDecisions;
  appliedPaths?: ReadonlySet<string>;
  pathErrors: ReadonlyMap<string, string>;
  disabled: boolean;
  readOnly?: boolean;
  ignored: boolean;
  applied: boolean;
  onKeep: (path: string) => void;
  onDisable: (path: string) => void;
  onToggleMod?: (path: string, enable: boolean) => void;
  onOpenFolder: (path: string) => void;
  onIgnoreGroup: () => void;
  onRestoreGroup: () => void;
}

function pathName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

function relativeDisplayPath(fullPath: string, modsRoot?: string | null): string {
  const formatted = formatWindowsPath(fullPath);
  if (!modsRoot) return formatted;
  const normRoot = formatWindowsPath(modsRoot).replace(/[\\/]+$/, '');
  if (formatted.toLowerCase().startsWith(`${normRoot.toLowerCase()}\\`)) {
    return formatted.slice(normRoot.length + 1);
  }
  return formatted;
}

export default function ConflictGroupCard({
  gameId = '',
  modsRoot = null,
  conflictSet,
  decisions,
  appliedPaths,
  pathErrors,
  disabled,
  readOnly = false,
  ignored,
  applied,
  onKeep,
  onDisable,
  onToggleMod,
  onOpenFolder,
  onIgnoreGroup,
  onRestoreGroup,
}: ConflictGroupCardProps) {
  const { t } = useTranslation(['scanner']);
  const { conflicts, modPaths } = conflictSet;
  const remainingEnabled = modPaths.filter((path) => decisions.get(path) !== 'disable');
  const readyToApply = remainingEnabled.length <= 1;
  const headingId = `conflict-${encodeURIComponent(conflictSet.key)}`;
  const hasDefinite = conflicts.some((conflict) => conflict.certainty === 'definite');
  const kinds = [...new Set(conflicts.map((conflict) => conflict.kind))];

  return (
    <section className="min-w-0" aria-labelledby={headingId}>
      <div className="mb-4 flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1">
          <h4
            id={headingId}
            className="truncate text-base font-medium text-base-content"
            title={modPaths.map(pathName).join(' / ')}
          >
            {modPaths.map(pathName).join(' / ')}
          </h4>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-base-content/60">
            <span>
              {ignored
                ? t('scanner:conflict_modal.ignored')
                : t(
                    `scanner:conflict_modal.${applied ? 'resolved' : readyToApply ? 'ready_to_apply' : 'unresolved'}`,
                  )}
            </span>
            <span aria-hidden="true">·</span>
            <span>
              {t('scanner:conflict_modal.group_summary', {
                mods: modPaths.length,
                conflicts: conflicts.length,
              })}
            </span>
            {kinds.map((kind) => (
              <span
                key={kind}
                className="badge badge-xs border-base-content/15 bg-base-200/70 text-base-content/75"
              >
                {t(`scanner:conflict_modal.kind.${kind}`)}
              </span>
            ))}
            <span
              className={`badge badge-xs ${hasDefinite ? 'badge-error badge-soft' : 'badge-warning badge-soft'}`}
            >
              {t(`scanner:conflict_modal.${hasDefinite ? 'definite' : 'potential'}`)}
            </span>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {!readOnly && !applied && (
            <button
              type="button"
              className="btn btn-sm min-h-9 btn-ghost"
              onClick={ignored ? onRestoreGroup : onIgnoreGroup}
              disabled={disabled}
            >
              {t(`scanner:conflict_modal.${ignored ? 'restore_group' : 'ignore_group'}`)}
            </button>
          )}
        </div>
      </div>

      {!readOnly && !ignored && !applied && (
        <p className="mb-3 text-sm text-base-content/65">{t('scanner:conflict_modal.keep_help')}</p>
      )}

      <div className="divide-y divide-base-content/10 overflow-hidden rounded-lg border border-base-content/10 bg-base-200/20">
        {modPaths.map((path) => {
          const name = pathName(path);
          const decision = decisions.get(path);
          const isModActive = !applied && !appliedPaths?.has(path);
          const evidence = [
            ...new Set(
              conflicts.flatMap((conflict) =>
                conflict.evidence
                  .filter((item) => item.mod_path === path)
                  .map((item) => `${fileName(item.source_path)} · ${item.section_name}`),
              ),
            ),
          ];
          return (
            <div
              key={path}
              className="grid min-w-0 grid-cols-1 items-center gap-x-3 gap-y-2 p-3 sm:grid-cols-[minmax(0,1fr)_auto]"
            >
              <div className="flex min-w-0 items-start gap-3 text-sm">
                <ModThumbnail
                  gameId={gameId}
                  folderPath={path}
                  sizeClassName="h-12 w-12 rounded-lg border border-base-content/10"
                  fallbackIcon={<Folder size={18} className="text-base-content/35" />}
                />
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium" title={name}>
                    {name}
                  </div>
                  <div
                    className="mt-0.5 truncate font-mono text-[11px] leading-4 text-base-content/50"
                    title={formatWindowsPath(path)}
                  >
                    {relativeDisplayPath(path, modsRoot)}
                  </div>
                  {evidence.length > 0 && (
                    <div
                      className="mt-1 flex min-w-0 items-start gap-1.5 text-[11px] leading-4 text-base-content/55"
                      title={evidence.join('\n')}
                    >
                      <FileCode2 size={12} className="mt-0.5 shrink-0 text-base-content/40" />
                      <span className="line-clamp-2 min-w-0 break-words">
                        {evidence.slice(0, 2).join(' · ')}
                        {evidence.length > 2 && ` · +${evidence.length - 2}`}
                      </span>
                    </div>
                  )}
                </div>
              </div>
              <div className="flex shrink-0 flex-wrap items-center gap-2">
                {!readOnly && !ignored && !applied && onToggleMod && (
                  <label className="flex min-h-9 cursor-pointer items-center gap-1.5 rounded-md border border-base-content/10 bg-base-100/60 px-2.5">
                    <input
                      type="checkbox"
                      role="switch"
                      className="toggle toggle-xs toggle-success"
                      checked={isModActive}
                      aria-label={t('scanner:conflict_modal.toggle_mod_active', { name })}
                      onChange={(event) => onToggleMod(path, event.target.checked)}
                      disabled={disabled || !isModActive}
                    />
                    <span className="text-xs font-medium text-base-content/75">
                      {t(
                        `scanner:conflict_modal.${isModActive ? 'active_switch' : 'disabled_switch'}`,
                      )}
                    </span>
                  </label>
                )}
                {!readOnly && !ignored && !applied && (
                  <div className="join rounded-md border border-base-content/10">
                    <button
                      type="button"
                      className={`btn btn-xs join-item min-h-9 px-2.5 ${
                        decision === 'keep' ? 'btn-success' : 'btn-ghost'
                      }`}
                      aria-label={t('scanner:conflict_modal.keep_enabled', { name })}
                      aria-pressed={decision === 'keep'}
                      onClick={() => onKeep(path)}
                      disabled={disabled}
                    >
                      {t('scanner:conflict_modal.keep')}
                    </button>
                    <button
                      type="button"
                      className={`btn btn-xs join-item min-h-9 px-2.5 ${
                        decision === 'disable' ? 'btn-error' : 'btn-ghost'
                      }`}
                      aria-label={t('scanner:conflict_modal.disable_mod', { name })}
                      aria-pressed={decision === 'disable'}
                      onClick={() => onDisable(path)}
                      disabled={disabled}
                    >
                      {t('scanner:conflict_modal.disable')}
                    </button>
                  </div>
                )}
                {!readOnly && !applied && (
                  <button
                    type="button"
                    className="btn btn-square btn-sm min-h-9 min-w-9 btn-ghost"
                    aria-label={t('scanner:conflict_modal.open_folder', { name })}
                    title={t('scanner:conflict_modal.open_folder', { name })}
                    onClick={() => onOpenFolder(path)}
                    disabled={disabled}
                  >
                    <FolderOpen size={15} />
                  </button>
                )}
              </div>

              {pathErrors.get(path) && (
                <p className="mt-2 text-xs text-error" role="alert">
                  {pathErrors.get(path)}
                </p>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
