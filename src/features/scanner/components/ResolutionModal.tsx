/**
 * Resolution Confirmation Modal.
 * Clearly shows which mod to keep, file sizes, and what happens to duplicates before applying.
 */

import { AlertTriangle, CheckCircle2, EyeOff, Info, Link2, Trash2 } from 'lucide-react';
import { useRef } from 'react';
import type { DupScanGroup, DuplicateSelection } from '@/entities/workspace';
import { useTranslation } from 'react-i18next';
import { formatBytes } from '../../../shared/lib/utils/formatters';
import { calculateSelectionSavingsBytes } from '../utils/resolutionRequests';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface Props {
  isOpen: boolean;
  selections: Map<string, DuplicateSelection>;
  groups: DupScanGroup[];
  onConfirm: () => void;
  onCancel: () => void;
  isPending?: boolean;
}

export default function ResolutionModal({
  isOpen,
  selections,
  groups,
  onConfirm,
  onCancel,
  isPending,
}: Props) {
  const { t } = useTranslation(['scanner', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  useDialogSync(dialogRef, isOpen);

  if (!isOpen) return null;

  const selectedGroups = Array.from(selections.entries())
    .map(([groupId, action]) => ({
      group: groups.find((g) => g.groupId === groupId),
      action,
    }))
    .filter((item): item is { group: DupScanGroup; action: NonNullable<DuplicateSelection> } =>
      Boolean(item.group && item.action),
    );

  const totalToDelete = selectedGroups.reduce(
    (acc, item) => (item.action.type === 'Keep' ? acc + item.group.members.length - 1 : acc),
    0,
  );
  const totalToHardlink = selectedGroups.filter((s) => s.action.type === 'Hardlink').length;
  const totalToIgnore = selectedGroups.filter((s) => s.action.type === 'Ignore').length;
  const hasNonExactKeep = selectedGroups.some(
    (item) => item.action.type === 'Keep' && item.group.confidenceScore !== 100,
  );
  const estimatedSavingsBytes = calculateSelectionSavingsBytes(selections, groups);
  const hardlinkSavingsBytes = selectedGroups.reduce((acc, item) => {
    const { action, group } = item;
    if (action.type !== 'Hardlink') return acc;
    const kept = group.members.find((m) => m.folderPath === action.targetPath);
    if (!kept) return acc;
    return (
      acc +
      group.members
        .filter((m) => m.folderPath !== kept.folderPath)
        .reduce((s, m) => s + m.totalSizeBytes, 0)
    );
  }, 0);

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-modal="true"
      aria-labelledby="resolution-modal-title"
      aria-describedby="resolution-modal-description"
      onCancel={(event) => {
        event.preventDefault();
        if (!isPending) onCancel();
      }}
      onClose={() => {
        if (!isPending) onCancel();
      }}
    >
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-2xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        <header className="flex shrink-0 items-center justify-between gap-3 border-b border-base-content/10 bg-base-200 px-5 py-4">
          <div className="min-w-0">
            <h3 id="resolution-modal-title" className="text-lg font-bold text-base-content">
              {t('scanner:resolution.title')}
            </h3>
            <p id="resolution-modal-description" className="mt-0.5 text-xs text-base-content/65">
              {t('scanner:resolution.summary', {
                count: selectedGroups.length,
                deleted: totalToDelete,
                ignored: totalToIgnore,
              })}
            </p>
          </div>
          {estimatedSavingsBytes > 0 && (
            <span className="badge badge-success badge-soft shrink-0 gap-1 font-semibold tabular-nums">
              {t('scanner:resolution.estimated_savings', {
                size: formatBytes(estimatedSavingsBytes),
              })}
            </span>
          )}
        </header>

        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-5">
          {(totalToHardlink > 0 || hasNonExactKeep) && (
            <div
              className={`flex items-start gap-2 rounded-lg border px-3.5 py-2.5 text-xs ${
                hasNonExactKeep
                  ? 'border-warning/30 bg-warning/10 text-warning'
                  : 'border-info/25 bg-info/10 text-info'
              }`}
            >
              {hasNonExactKeep ? (
                <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
              ) : (
                <Info size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
              )}
              <div className="space-y-0.5 text-base-content/85">
                {totalToHardlink > 0 && (
                  <p>
                    {t('scanner:resolution.hardlink_summary', {
                      hardlinked: totalToHardlink,
                      saved: formatBytes(hardlinkSavingsBytes),
                    })}
                  </p>
                )}
                {hasNonExactKeep && <p>{t('scanner:resolution.non_exact_warning')}</p>}
              </div>
            </div>
          )}

          <div className="space-y-2.5" role="list">
            {selectedGroups.map(({ group, action }) => {
              const target =
                action.type === 'Ignore'
                  ? null
                  : (group.members.find((m) => m.folderPath === action.targetPath) ?? null);
              const others =
                action.type === 'Ignore'
                  ? []
                  : group.members.filter((m) => m.folderPath !== action.targetPath);

              return (
                <div
                  key={group.groupId}
                  role="listitem"
                  className="rounded-xl border border-base-300 bg-base-200/30 p-3.5"
                >
                  {action.type === 'Keep' && (
                    <div className="space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2 text-sm">
                          <CheckCircle2
                            size={16}
                            className="shrink-0 text-success"
                            aria-hidden="true"
                          />
                          <span className="text-xs font-semibold text-success">
                            {t('scanner:resolution.keep_label')}
                          </span>
                          <span className="truncate font-semibold text-base-content">
                            {target?.displayName}
                          </span>
                        </div>
                        {target && (
                          <span className="shrink-0 text-xs font-medium tabular-nums text-base-content/65">
                            {formatBytes(target.totalSizeBytes)}
                          </span>
                        )}
                      </div>
                      <div className="space-y-1 border-l-2 border-error/30 pl-3 text-xs text-base-content/75">
                        <div className="flex items-center gap-1.5 text-error">
                          <Trash2 size={12} className="shrink-0" aria-hidden="true" />
                          <span>
                            {t(
                              group.confidenceScore === 100
                                ? 'scanner:resolution.delete_others'
                                : 'scanner:resolution.delete_others_non_exact',
                              { count: others.length },
                            )}
                          </span>
                        </div>
                        {others.map((other) => (
                          <div
                            key={other.folderPath}
                            className="flex items-center justify-between gap-2 text-base-content/65"
                          >
                            <span className="truncate">{other.displayName}</span>
                            <span className="shrink-0 tabular-nums">
                              {formatBytes(other.totalSizeBytes)}
                            </span>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}

                  {action.type === 'Hardlink' && (
                    <div className="space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2 text-sm">
                          <Link2 size={16} className="shrink-0 text-info" aria-hidden="true" />
                          <span className="text-xs font-semibold text-info">
                            {t('scanner:resolution.hardlink_label')}
                          </span>
                          <span className="truncate font-semibold text-base-content">
                            {target?.displayName}
                          </span>
                        </div>
                        {target && (
                          <span className="shrink-0 text-xs font-medium tabular-nums text-base-content/65">
                            {formatBytes(target.totalSizeBytes)}
                          </span>
                        )}
                      </div>
                      <div className="space-y-1 border-l-2 border-info/30 pl-3 text-xs text-base-content/75">
                        <p className="text-info">
                          {t('scanner:resolution.hardlink_others', { count: others.length })}
                        </p>
                        {others.map((other) => (
                          <div
                            key={other.folderPath}
                            className="flex items-center justify-between gap-2 text-base-content/65"
                          >
                            <span className="truncate">{other.displayName}</span>
                            <span className="shrink-0 tabular-nums">
                              {formatBytes(other.totalSizeBytes)}
                            </span>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}

                  {action.type === 'Ignore' && (
                    <div className="flex items-center gap-2 text-sm">
                      <EyeOff
                        size={16}
                        className="shrink-0 text-base-content/55"
                        aria-hidden="true"
                      />
                      <span className="text-xs font-semibold text-base-content/70">
                        {t('scanner:resolution.ignore_label')}
                      </span>
                      <span className="truncate text-xs text-base-content/65">
                        {t('scanner:resolution.ignore_desc', { count: group.members.length })}
                      </span>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>

        <footer className="flex shrink-0 items-center justify-end gap-2 border-t border-base-content/10 bg-base-100 px-5 py-3.5">
          <button type="button" className="btn btn-ghost" onClick={onCancel} disabled={isPending}>
            {t('common:actions.cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary px-6"
            onClick={onConfirm}
            disabled={isPending}
          >
            {isPending ? (
              <>
                <span className="loading loading-spinner loading-xs" aria-hidden="true" />
                {t('scanner:resolution.processing')}
              </>
            ) : (
              t('scanner:resolution.confirm_button')
            )}
          </button>
        </footer>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          onClick={() => {
            if (!isPending) onCancel();
          }}
        >
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
