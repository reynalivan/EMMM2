import { useDialogSync } from '../../../shared/lib/hooks/useDialogSync';
import { formatAppError } from '../../../shared/lib/appError';
import { useRef, useState } from 'react';
import { X, Trash2, ShieldAlert, ShieldOff, Info } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { commands } from '../../../shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import type { IgnoredConflict } from '@/entities/workspace';
import { applyRuntimeMutationResult } from '@/features/workspace-runtime';

interface IgnoreManagementModalProps {
  open: boolean;
  onClose: () => void;
}

export default function IgnoreManagementModal({ open, onClose }: IgnoreManagementModalProps) {
  const { t } = useTranslation(['folder_grid', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [revokingIds, setRevokingIds] = useState<Set<string>>(() => new Set());

  const {
    data: ignoredConflicts = [],
    isLoading,
    isError,
    error,
    refetch,
  } = useQuery<IgnoredConflict[]>({
    queryKey: ['ignored-conflicts', activeGameId],
    queryFn: () => commands.listIgnoredObjectConflicts(activeGameId!),
    enabled: open && !!activeGameId,
  });

  useDialogSync(dialogRef, open);

  const handleRevoke = async (objectId: string) => {
    if (!activeGameId || revokingIds.has(objectId)) return;
    setRevokingIds((prev) => new Set(prev).add(objectId));
    try {
      await commands.revokeObjectConflict(activeGameId, objectId);
      toast.success(t('ignore_management.toast_revoked'));
      await refetch();
      void applyRuntimeMutationResult(queryClient, ['workspaceStructure', 'conflictsOnly']);
    } catch (err) {
      toast.error(t('ignore_management.toast_revoke_failed', { error: formatAppError(err) }));
    } finally {
      setRevokingIds((prev) => {
        const next = new Set(prev);
        next.delete(objectId);
        return next;
      });
    }
  };

  return (
    <dialog ref={dialogRef} className="modal modal-bottom sm:modal-middle" onClose={onClose}>
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-2xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-base-content/10 bg-base-200 px-5 py-4">
          <div className="flex items-center gap-3">
            <ShieldOff className="text-base-content/60" size={18} />
            <div>
              <h3 className="text-base font-medium text-base-content">
                {t('ignore_management.title')}
              </h3>
              <p className="mt-0.5 text-sm text-base-content/65">
                {t('ignore_management.subtitle')}
              </p>
            </div>
          </div>
          <button className="btn btn-ghost btn-sm btn-circle" onClick={onClose}>
            <X size={20} />
          </button>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-5">
          {isLoading ? (
            <div className="flex flex-col items-center justify-center py-10 text-base-content/65">
              <span className="loading loading-spinner loading-md mb-2" />
              <p className="text-sm">{t('common:states.loading')}</p>
            </div>
          ) : isError ? (
            <div role="alert" className="alert alert-error text-sm">
              <span>{formatAppError(error)}</span>
            </div>
          ) : ignoredConflicts.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-10 text-center text-base-content/65">
              <ShieldAlert size={32} className="mb-3" />
              <p className="text-sm font-medium text-base-content">
                {t('ignore_management.empty_title')}
              </p>
              <p className="mt-1 text-sm">{t('ignore_management.empty_subtitle')}</p>
            </div>
          ) : (
            <div className="max-h-[50vh] space-y-2 overflow-y-auto pr-2 scrollbar-thin">
              {ignoredConflicts.map((item) => (
                <div
                  key={item.id}
                  className="group flex items-center justify-between gap-4 rounded-lg border border-base-content/10 bg-base-200/50 p-3 transition-colors duration-150 hover:bg-base-200"
                >
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2 mb-1">
                      <span className="truncate text-sm font-medium text-base-content">
                        {item.object_name || t('ignore_management.unknown_object')}
                      </span>
                      <span className="rounded bg-base-300 px-1.5 py-0.5 font-mono text-xs tabular-nums text-base-content/70">
                        {item.object_id.slice(0, 8)}
                      </span>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {(item.mod_names ?? []).map((name, idx) => (
                        <span
                          key={idx}
                          className="badge badge-ghost badge-sm border-base-content/10 text-xs"
                        >
                          {name}
                        </span>
                      ))}
                    </div>
                  </div>
                  <button
                    className="btn btn-ghost btn-sm gap-2 text-error opacity-70 transition-opacity hover:opacity-100 focus-visible:opacity-100"
                    onClick={() => void handleRevoke(item.object_id)}
                    disabled={revokingIds.has(item.object_id)}
                    title={t('ignore_management.revoke_title')}
                  >
                    <Trash2 size={16} />
                    <span className="hidden sm:inline">{t('ignore_management.revoke')}</span>
                  </button>
                </div>
              ))}
            </div>
          )}

          <div className="mt-5 flex items-start gap-2 border-t border-base-content/10 pt-4 text-base-content/70">
            <Info size={16} className="mt-0.5 shrink-0" />
            <p className="text-sm leading-relaxed">{t('ignore_management.note')}</p>
          </div>

          <div className="mt-6 flex justify-end">
            <button className="btn btn-primary btn-sm px-8" onClick={onClose}>
              {t('common:actions.done')}
            </button>
          </div>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop bg-base-300/40">
        <button tabIndex={-1}>{t('common:actions.close')}</button>
      </form>
    </dialog>
  );
}
