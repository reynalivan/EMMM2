import { useEffect, useRef, useState } from 'react';
import { AlertCircle, CheckCircle2, FileDiff, Link2, Loader2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useInspectDuplicateGroup } from '../hooks/useDedup';
import { formatBytes, formatRelativeDate } from '../../../shared/lib/utils/formatters';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { formatAppError } from '../../../shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface Props {
  isOpen: boolean;
  gameId: string;
  groupId: string | null;
  onClose: () => void;
}

export default function GroupComparisonModal({ isOpen, gameId, groupId, onClose }: Props) {
  const { t } = useTranslation(['scanner', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [showAllFiles, setShowAllFiles] = useState(false);
  useEffect(() => {
    setShowAllFiles(false);
  }, [groupId]);
  useDialogSync(dialogRef, isOpen && Boolean(groupId));
  const {
    data: inspection,
    isLoading,
    error,
  } = useInspectDuplicateGroup(gameId, isOpen ? groupId : null);

  if (!isOpen || !groupId) return null;

  const diffFiles = inspection
    ? inspection.files.filter((file) => file.status !== 'identical')
    : [];
  const visibleFiles =
    inspection && !showAllFiles && diffFiles.length > 0 ? diffFiles : (inspection?.files ?? []);

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-modal="true"
      aria-labelledby="compare-modal-title"
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClose={onClose}
    >
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-3xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        <div className="flex shrink-0 items-center justify-between border-b border-base-content/10 bg-base-200 px-5 py-4">
          <div className="flex items-center gap-2">
            <FileDiff className="size-[18px] text-primary" aria-hidden="true" />
            <h3 id="compare-modal-title" className="text-lg font-bold">
              {t('scanner:compare.title')}
            </h3>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-ghost btn-circle"
            onClick={onClose}
            aria-label={t('scanner:compare.close')}
          >
            <X size={18} />
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-5">
          {isLoading && (
            <div className="flex items-center justify-center gap-2 py-10 text-sm text-base-content/70">
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
              <span>{t('scanner:compare.loading')}</span>
            </div>
          )}

          {error && (
            <div className="alert alert-error">
              <AlertCircle className="h-5 w-5" aria-hidden="true" />
              <div>
                <div className="font-semibold">{t('scanner:compare.error')}</div>
                <div className="text-xs">{formatAppError(error)}</div>
              </div>
            </div>
          )}

          {inspection && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-base-300 bg-base-200/40 px-4 py-3 text-xs">
                <span className="font-medium text-base-content/85">
                  {t('scanner:compare.shared_bytes', {
                    size: formatBytes(inspection.sharedExactBytes),
                  })}
                </span>
                {inspection.canHardlink ? (
                  <span className="badge badge-info badge-soft badge-sm gap-1">
                    <Link2 size={12} aria-hidden="true" />
                    {t('scanner:compare.hardlink_ready')}
                  </span>
                ) : inspection.hardlinkBlockReason ? (
                  <span
                    className="badge badge-warning badge-soft badge-sm gap-1"
                    title={inspection.hardlinkBlockReason}
                  >
                    <AlertCircle size={12} aria-hidden="true" />
                    {t('scanner:compare.hardlink_unavailable', {
                      defaultValue: "Can't share disk space",
                    })}
                  </span>
                ) : null}
              </div>

              <div className="grid gap-2.5 sm:grid-cols-2">
                {inspection.members.map((member, index) => (
                  <div
                    key={member.folderPath}
                    title={formatWindowsPath(member.folderPath)}
                    className="space-y-1.5 rounded-xl border border-base-300 bg-base-200/30 p-3.5 text-xs"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="badge badge-sm bg-base-content font-bold text-base-100">
                          {String.fromCharCode(65 + index)}
                        </span>
                        <span className="truncate text-sm font-semibold text-base-content">
                          {member.displayName}
                        </span>
                      </div>
                      <span
                        className={`badge badge-xs shrink-0 ${
                          member.isEnabled ? 'badge-success' : 'badge-ghost'
                        }`}
                      >
                        {member.isEnabled
                          ? t('scanner:table.member_enabled')
                          : t('scanner:table.member_disabled')}
                      </span>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5 text-xs text-base-content/65">
                      <span className="font-medium tabular-nums text-base-content/85">
                        {formatBytes(member.totalSizeBytes)}
                      </span>
                      <span>·</span>
                      <span>{t('scanner:table.file_count', { count: member.fileCount })}</span>
                      {member.modifiedAt !== null && (
                        <>
                          <span>·</span>
                          <span>{formatRelativeDate(member.modifiedAt * 1000, t)}</span>
                        </>
                      )}
                    </div>
                    {member.collectionNames.length > 0 && (
                      <div className="truncate text-[11px] font-medium text-primary">
                        {t('scanner:table.in_collection', {
                          names: member.collectionNames.join(', '),
                        })}
                      </div>
                    )}
                  </div>
                ))}
              </div>

              {diffFiles.length === 0 ? (
                <div className="space-y-2 rounded-xl border border-success/25 bg-success/10 px-4 py-5 text-center">
                  <CheckCircle2 className="mx-auto size-6 text-success" aria-hidden="true" />
                  <p className="text-sm font-medium text-base-content">
                    {t('scanner:compare.all_identical', {
                      count: inspection.files.length,
                      defaultValue: `All ${inspection.files.length} files are identical — safe to keep just one copy.`,
                    })}
                  </p>
                  {inspection.files.length > 0 && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs"
                      onClick={() => setShowAllFiles((open) => !open)}
                    >
                      {showAllFiles
                        ? t('scanner:compare.hide_files', { defaultValue: 'Hide file list' })
                        : t('scanner:compare.show_all_files', {
                            count: inspection.files.length,
                            defaultValue: `Show all ${inspection.files.length} files`,
                          })}
                    </button>
                  )}
                </div>
              ) : (
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="text-xs font-medium text-base-content/70">
                    {t('scanner:compare.diff_count', {
                      count: diffFiles.length,
                      defaultValue: `${diffFiles.length} file(s) differ`,
                    })}
                  </p>
                  <div className="join">
                    <button
                      type="button"
                      className={`btn btn-xs join-item ${!showAllFiles ? 'btn-primary' : 'btn-ghost'}`}
                      onClick={() => setShowAllFiles(false)}
                    >
                      {t('scanner:compare.diff_only', {
                        count: diffFiles.length,
                        defaultValue: `Differences (${diffFiles.length})`,
                      })}
                    </button>
                    <button
                      type="button"
                      className={`btn btn-xs join-item ${showAllFiles ? 'btn-primary' : 'btn-ghost'}`}
                      onClick={() => setShowAllFiles(true)}
                    >
                      {t('scanner:compare.all_files', {
                        count: inspection.files.length,
                        defaultValue: `All (${inspection.files.length})`,
                      })}
                    </button>
                  </div>
                </div>
              )}

              {(diffFiles.length > 0 || showAllFiles) && (
                <div className="max-h-72 overflow-auto rounded-xl border border-base-300">
                  <table className="table table-xs table-pin-rows w-full">
                    <thead>
                      <tr className="bg-base-200">
                        <th>{t('scanner:compare.file_path')}</th>
                        <th>{t('scanner:compare.file_status')}</th>
                        {inspection.members.map((member, index) => (
                          <th key={member.folderPath} className="text-right">
                            {String.fromCharCode(65 + index)}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {visibleFiles.map((file) => (
                        <tr key={file.relPath}>
                          <td className="max-w-64" title={file.relPath}>
                            <div className="truncate text-[11px] text-base-content/85">
                              {file.relPath}
                            </div>
                            {file.note && (
                              <div className="truncate text-[10px] text-base-content/55">
                                {file.note}
                              </div>
                            )}
                          </td>
                          <td>
                            <span
                              className={`badge badge-xs gap-1 ${
                                file.status === 'identical'
                                  ? 'badge-ghost'
                                  : file.status === 'modified'
                                    ? 'badge-warning'
                                    : file.status === 'movedOrRenamed'
                                      ? 'badge-accent badge-soft'
                                      : 'badge-info'
                              }`}
                            >
                              {file.status === 'identical' && <CheckCircle2 size={10} />}
                              {t(`scanner:compare.status_${file.status}`)}
                            </span>
                          </td>
                          {file.memberSizes.map((size, idx) => (
                            <td
                              key={idx}
                              className="text-right text-[11px] tabular-nums text-base-content/75"
                            >
                              {size === null ? t('scanner:compare.absent') : formatBytes(size)}
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </>
          )}
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button type="button" onClick={onClose}>
          {t('scanner:compare.close')}
        </button>
      </form>
    </dialog>
  );
}
