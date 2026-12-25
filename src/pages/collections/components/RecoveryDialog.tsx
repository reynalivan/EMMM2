import { useRef, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { AlertTriangle, Loader2, RotateCcw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { PipelineTask, RecoveryAction } from '@/entities/task';
import { toast } from '@/shared/ui/toast';
import { formatAppError } from '../../../shared/lib/appError';
import {
  isFolderConflictMutationError,
  notifyFolderConflictMutationError,
  openFolderConflictsForGame,
} from '@/features/workspace-runtime';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface RecoveryDialogProps {
  tasks: PipelineTask[];
  onResolved: (remainingTasks: PipelineTask[]) => void;
  onClose?: () => void;
}

export function RecoveryDialog({ tasks, onResolved, onClose }: RecoveryDialogProps) {
  const { t } = useTranslation(['collections', 'folder_grid', 'common']);
  const [pendingAction, setPendingAction] = useState<RecoveryAction | null>(null);
  const [conflictError, setConflictError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const primaryTask = tasks[0] ?? null;

  useDialogSync(dialogRef, tasks.length > 0);

  const resolveMutation = useMutation({
    mutationFn: async ({ taskId, action }: { taskId: string; action: RecoveryAction }) => {
      await commands.resolveRecoveryTask(taskId, action);
      try {
        return await commands.appStartupCheck();
      } catch (checkError) {
        console.warn('Could not refresh startup recovery tasks after resolution:', checkError);
        toast.error(
          t('recovery.toast.refresh_failed', {
            error: formatAppError(checkError),
            defaultValue:
              'Recovery task resolved, but remaining tasks could not be refreshed: {{error}}',
          }),
          5000,
        );
        return tasks.filter((task) => task.id !== taskId);
      }
    },
  });

  const handleResolve = async (action: RecoveryAction) => {
    if (!primaryTask) {
      return;
    }

    setPendingAction(action);
    setConflictError(null);
    try {
      const remainingTasks = await resolveMutation.mutateAsync({
        taskId: primaryTask.id,
        action,
      });
      const successKey =
        action === 'RETRY'
          ? 'recovery.toast.resumed'
          : action === 'ROLLBACK'
            ? 'recovery.toast.rolled_back'
            : 'recovery.toast.ignored';
      toast.success(t(successKey), 5000);
      onResolved(remainingTasks);
    } catch (e) {
      const formattedError = formatAppError(e);
      if (isFolderConflictMutationError(e)) {
        setConflictError(formattedError);
        notifyFolderConflictMutationError(e, primaryTask.game_id, {
          onOpen: onClose,
        });
        return;
      }
      const failureKey =
        action === 'RETRY'
          ? 'recovery.toast.resume_failed'
          : action === 'ROLLBACK'
            ? 'recovery.toast.rollback_failed'
            : 'recovery.toast.ignore_failed';
      toast.error(t(failureKey, { error: formattedError }), 5000);
    } finally {
      setPendingAction(null);
    }
  };

  const handleDismiss = () => {
    if (pendingAction !== null) {
      return;
    }
    onClose?.();
  };

  if (tasks.length === 0) return null;

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-labelledby="recovery-dialog-title"
      onCancel={(event) => {
        event.preventDefault();
        handleDismiss();
      }}
    >
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-lg flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        <div className="flex shrink-0 items-start justify-between gap-3 border-b border-base-content/10 p-5">
          <div className="flex items-start gap-3">
            <div className="shrink-0 rounded-md bg-base-200 p-1.5 text-warning">
              <AlertTriangle size={18} />
            </div>
            <div>
              <h2
                id="recovery-dialog-title"
                className="mb-1 text-base font-medium text-base-content"
              >
                {t('recovery.title')}
              </h2>
              <p className="text-base-content/70 text-sm">{t('recovery.desc')}</p>
            </div>
          </div>
          {onClose && (
            <button
              type="button"
              className="btn btn-ghost btn-sm btn-square shrink-0"
              onClick={handleDismiss}
              disabled={pendingAction !== null}
              aria-label={t('common:actions.close', 'Close')}
            >
              <X size={16} />
            </button>
          )}
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-6">
          <h3 className="font-semibold mb-3">{t('recovery.pending', { count: tasks.length })}</h3>
          <div className="bg-base-200 rounded-lg p-3 max-h-40 overflow-y-auto custom-scrollbar mb-6 border border-base-300 space-y-2">
            {tasks.map((task) => (
              <div
                key={task.id}
                className="flex flex-col text-sm bg-base-100 p-2 rounded border border-base-300"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate font-medium text-base-content" title={task.id}>
                    {task.task_type}
                  </span>
                  <span className="badge badge-warning badge-soft badge-sm shrink-0">
                    {task.status}
                  </span>
                </div>
                {task.target_id && (
                  <div className="mt-1 truncate text-xs text-base-content/60">
                    {t('recovery.labels.target')} {task.target_id}
                  </div>
                )}
              </div>
            ))}
          </div>

          <p className="mb-5 rounded-md border border-warning/20 bg-warning/5 p-3 text-sm text-base-content/80">
            <span className="mb-1 flex items-center gap-2 font-medium text-warning">
              <RotateCcw size={16} /> {t('recovery.important')}
            </span>
            {t('recovery.warning')}
          </p>

          {conflictError && primaryTask && (
            <div className="mb-5 flex flex-col gap-2 rounded-md border border-error/25 bg-error/10 p-3 text-sm text-base-content">
              <p className="text-error">{conflictError}</p>
              <div className="flex justify-end">
                <button
                  type="button"
                  className="btn btn-error btn-sm"
                  onClick={() => {
                    onClose?.();
                    void openFolderConflictsForGame(primaryTask.game_id);
                  }}
                >
                  {t('folder_grid:conflict_manager.resolve')}
                </button>
              </div>
            </div>
          )}

          <div className="flex justify-end gap-2">
            <button
              className="btn btn-ghost w-full sm:w-auto"
              onClick={() => void handleResolve('IGNORE')}
              disabled={pendingAction !== null}
            >
              {pendingAction === 'IGNORE' ? (
                <>
                  <Loader2 className="animate-spin" size={18} />
                  {t('recovery.actions.ignoring')}
                </>
              ) : (
                t('recovery.actions.ignore')
              )}
            </button>
            <button
              className="btn btn-warning w-full sm:w-auto"
              onClick={() => void handleResolve('ROLLBACK')}
              disabled={pendingAction !== null}
            >
              {pendingAction === 'ROLLBACK' ? (
                <>
                  <Loader2 className="animate-spin" size={18} />
                  {t('recovery.actions.rolling_back')}
                </>
              ) : (
                t('recovery.actions.rollback')
              )}
            </button>
            <button
              className="btn btn-primary w-full sm:w-auto"
              onClick={() => void handleResolve('RETRY')}
              disabled={pendingAction !== null}
            >
              {pendingAction === 'RETRY' ? (
                <>
                  <Loader2 className="animate-spin" size={18} />
                  {t('recovery.actions.resuming')}
                </>
              ) : (
                t('recovery.actions.resume')
              )}
            </button>
          </div>
        </div>
      </div>
      {onClose && (
        <form method="dialog" className="modal-backdrop">
          <button
            type="button"
            onClick={handleDismiss}
            disabled={pendingAction !== null}
            aria-label={t('collections:recovery.close_backdrop', 'Close backdrop')}
          >
            {t('collections:recovery.close_lower', 'close')}
          </button>
        </form>
      )}
    </dialog>
  );
}
