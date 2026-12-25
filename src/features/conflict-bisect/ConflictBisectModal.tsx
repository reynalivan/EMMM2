import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertCircle, Check, Loader2, RotateCcw, Search, Undo2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { BisectScope, BisectSession } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { toast } from '@/shared/ui/toast';

export type { BisectScope, BisectSession };

interface ConflictBisectModalProps {
  open: boolean;
  gameId: string;
  scope: BisectScope;
  rootPath: string;
  autoStartIfIdle?: boolean;
  onClose: () => void;
  onChanged?: () => void;
}

export function ConflictBisectModal({
  open,
  gameId,
  scope,
  rootPath,
  autoStartIfIdle = false,
  onClose,
  onChanged,
}: ConflictBisectModalProps) {
  const { t } = useTranslation('common');
  const [session, setSession] = useState<BisectSession | null>(null);
  const [initializing, setInitializing] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const autoStartedRef = useRef(false);
  const sessionEpochRef = useRef(0);
  const onChangedRef = useRef(onChanged);

  useEffect(() => {
    onChangedRef.current = onChanged;
  }, [onChanged]);

  const loadSession = useCallback(
    async (epoch: number) => {
      const isStale = () => sessionEpochRef.current !== epoch;
      setInitializing(true);
      setStartError(null);
      try {
        const current = await commands.bisectGetSession(gameId);
        if (isStale()) return;
        if (!current && autoStartIfIdle && !autoStartedRef.current && rootPath.trim()) {
          autoStartedRef.current = true;
          const started = await commands.bisectStart({
            game_id: gameId,
            scope,
            root_path: rootPath,
            candidates: [],
            pinned_exclusions: [],
          });
          if (isStale()) return;
          setSession(started);
          onChangedRef.current?.();
          return;
        }
        setSession(current);
      } catch (err) {
        if (!isStale()) {
          const message = formatAppError(err);
          setStartError(message);
          toast.error(message);
        }
      } finally {
        if (!isStale()) setInitializing(false);
      }
    },
    [autoStartIfIdle, gameId, rootPath, scope],
  );

  useEffect(() => {
    sessionEpochRef.current += 1;
    if (!open) {
      autoStartedRef.current = false;
      setSession(null);
      setStartError(null);
      setInitializing(false);
      setBusy(false);
      return;
    }
    const epoch = sessionEpochRef.current;
    void loadSession(epoch);
    return () => {
      sessionEpochRef.current += 1;
    };
  }, [loadSession, open]);

  if (!open) return null;

  const handleRequestClose = () => {
    if (!busy) onClose();
  };

  const runGuardedBusy = async (
    work: (isStale: () => boolean) => Promise<void>,
    onError: (message: string) => void,
  ) => {
    const epoch = sessionEpochRef.current;
    const isStale = () => sessionEpochRef.current !== epoch;
    setBusy(true);
    try {
      await work(isStale);
    } catch (error) {
      if (!isStale()) onError(formatAppError(error));
    } finally {
      if (!isStale()) setBusy(false);
    }
  };

  const runSessionAction = (action: () => Promise<BisectSession>) =>
    runGuardedBusy(
      async (isStale) => {
        const next = await action();
        if (isStale()) return;
        setSession(next);
        onChangedRef.current?.();
      },
      (msg) => toast.error(msg),
    );

  const handleStart = () => {
    setStartError(null);
    return runGuardedBusy(
      async (isStale) => {
        const started = await commands.bisectStart({
          game_id: gameId,
          scope,
          root_path: rootPath,
          candidates: [],
          pinned_exclusions: [],
        });
        if (isStale()) return;
        setSession(started);
        onChangedRef.current?.();
      },
      (message) => {
        setStartError(message);
        toast.error(message);
      },
    );
  };

  const handleVerdict = (fixed: boolean) => {
    if (!session) return;
    return runSessionAction(() =>
      commands.bisectSubmitVerdict(gameId, session.session_id, session.version, fixed),
    );
  };

  const handleUndo = () => {
    if (!session) return;
    return runSessionAction(() =>
      commands.bisectUndoStep(gameId, session.session_id, session.version),
    );
  };

  const handleFinalize = (keepDisabled: boolean) => {
    if (!session) return;
    return runGuardedBusy(
      async (isStale) => {
        await commands.bisectFinalize(gameId, session.session_id, keepDisabled);
        if (isStale()) return;
        toast.success(t('bisect.finalized'));
        setSession(null);
        onChangedRef.current?.();
        onClose();
      },
      (msg) => toast.error(msg),
    );
  };

  const handleAbort = () => {
    if (!session) {
      handleRequestClose();
      return;
    }
    return runGuardedBusy(
      async (isStale) => {
        await commands.bisectAbort(gameId, session.session_id);
        if (isStale()) return;
        toast.info(t('bisect.aborted'));
        setSession(null);
        onChangedRef.current?.();
        onClose();
      },
      (msg) => toast.error(msg),
    );
  };

  const currentStep = !session ? 1 : session.status === 'found' ? 3 : 2;
  const folderNameOnly = (path: string | null | undefined): string => {
    if (!path) return '-';
    const cleaned = path.replace(/[\\/]+$/, '');
    const parts = cleaned.split(/[\\/]/);
    return parts[parts.length - 1] || path;
  };

  return (
    <AppModal
      open={open}
      size="sm"
      portalTarget="body"
      ariaLabel={t('bisect.title')}
      title={
        <span className="flex items-center gap-2 text-sm font-semibold">
          <Search size={16} className="text-primary" aria-hidden="true" />
          {t('bisect.title')}
        </span>
      }
      disableClose={busy}
      onClose={handleRequestClose}
    >
      {!initializing && !(busy && !session) && (
        <div
          className="mb-4 flex items-center gap-2 text-[11px]"
          aria-label={t('bisect.steps_label', { defaultValue: 'Troubleshooting steps' })}
        >
          {[
            { num: 1, label: t('bisect.step_1', { defaultValue: 'Start' }) },
            { num: 2, label: t('bisect.step_2', { defaultValue: 'Test in game' }) },
            { num: 3, label: t('bisect.step_3', { defaultValue: 'Found' }) },
          ].map((step, index) => (
            <div key={step.num} className="flex flex-1 items-center gap-1.5">
              <span
                className={`grid h-5 w-5 shrink-0 place-items-center rounded-full text-[10px] font-semibold ${
                  currentStep === step.num
                    ? 'bg-primary text-primary-content'
                    : currentStep > step.num
                      ? 'bg-success/20 text-success'
                      : 'bg-base-300/70 text-base-content/45'
                }`}
              >
                {currentStep > step.num ? <Check size={11} aria-hidden="true" /> : step.num}
              </span>
              <span
                className={`truncate ${
                  currentStep === step.num
                    ? 'font-semibold text-base-content'
                    : 'text-base-content/50'
                }`}
              >
                {step.label}
              </span>
              {index < 2 && <span className="h-px flex-1 bg-base-content/10" aria-hidden="true" />}
            </div>
          ))}
        </div>
      )}

      {initializing || (busy && !session) ? (
        <div className="flex flex-col items-center justify-center gap-2.5 py-6 text-xs text-base-content/75">
          <Loader2
            size={22}
            className="animate-spin text-primary motion-reduce:animate-none"
            aria-hidden="true"
          />
          <span>{t('bisect.starting')}</span>
        </div>
      ) : !session ? (
        <div className="flex flex-col gap-3 text-xs">
          <div className="space-y-1.5 rounded-lg border border-base-content/10 bg-base-200/40 p-3">
            <p className="text-sm font-medium text-base-content">
              {t('bisect.intro_title', { defaultValue: 'Let us find the broken mod for you' })}
            </p>
            <p className="leading-relaxed text-base-content/70">
              {t('bisect.intro_desc', {
                defaultValue:
                  "We'll temporarily turn off half of your mods at a time until we pinpoint the one causing trouble. Your files stay safe.",
              })}
            </p>
            {rootPath.trim() && (
              <p className="pt-1 text-[11px] text-base-content/50" title={rootPath}>
                {t('bisect.folder_label', { defaultValue: 'Checking folder:' })}{' '}
                <span className="font-medium text-base-content/75">{folderNameOnly(rootPath)}</span>
              </p>
            )}
          </div>
          {startError && (
            <div className="flex items-start gap-2 rounded-lg border border-error/30 bg-error/10 p-2.5 text-error">
              <AlertCircle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
              <span className="break-words">{startError}</span>
            </div>
          )}
          <div className="flex justify-end gap-2">
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              disabled={busy}
              onClick={handleRequestClose}
            >
              {t('actions.cancel')}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busy}
              onClick={() => void handleStart()}
            >
              {t('bisect.start')}
            </button>
          </div>
        </div>
      ) : session.status === 'found' ? (
        <div className="flex flex-col gap-3 text-xs">
          <div className="rounded-lg border border-success/30 bg-success/10 p-3.5">
            <p className="font-semibold text-success">{t('bisect.found_title')}</p>
            <p
              className="mt-1 truncate text-sm font-semibold text-base-content"
              title={session.culprit ?? undefined}
            >
              {folderNameOnly(session.culprit)}
            </p>
          </div>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              disabled={busy}
              onClick={() => void handleFinalize(false)}
            >
              {t('bisect.restore_all')}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busy}
              onClick={() => void handleFinalize(true)}
            >
              {t('bisect.keep_disabled')}
            </button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-3 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <span className="badge badge-outline badge-sm tabular-nums">
              {t('bisect.remaining', { count: session.remaining.length })}
            </span>
            <span className="badge badge-warning badge-soft badge-sm tabular-nums">
              {t('bisect.disabled_count', { count: session.current_disabled_batch.length })}
            </span>
            {busy && (
              <Loader2
                size={13}
                className="animate-spin text-primary motion-reduce:animate-none"
                aria-hidden="true"
              />
            )}
          </div>
          <div className="space-y-1.5 rounded-lg border border-base-content/10 bg-base-200/40 p-3">
            <p className="text-sm font-medium text-base-content">{t('bisect.prompt')}</p>
            <p className="text-xs text-base-content/65">
              {t('bisect.step_hint', {
                defaultValue: '1. Press F10 in game to reload.  2. Check if the problem is gone.',
              })}
            </p>
          </div>
          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              className="btn btn-outline btn-sm"
              disabled={busy}
              onClick={() => void handleVerdict(false)}
            >
              {t('bisect.still_broken')}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm gap-1"
              disabled={busy}
              onClick={() => void handleVerdict(true)}
            >
              <Check size={14} aria-hidden="true" />
              {t('bisect.fixed')}
            </button>
          </div>
          <div className="flex items-center justify-between border-t border-base-content/10 pt-2">
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              disabled={busy || session.history.length === 0}
              onClick={() => void handleUndo()}
            >
              <Undo2 size={12} aria-hidden="true" />
              {t('bisect.undo')}
            </button>
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1 text-error"
              disabled={busy}
              onClick={() => void handleAbort()}
            >
              <RotateCcw size={12} aria-hidden="true" />
              {t('bisect.abort')}
            </button>
          </div>
        </div>
      )}
    </AppModal>
  );
}
