import { useQueryClient } from '@tanstack/react-query';
import { LoaderCircle, Lock, Unlock } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { SwapLockKeyFilter, SwapLockStatusDto } from '@/shared/api/tauri/bindings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface SwapLockDialogProps {
  open: boolean;
  gameId: string | null;
  folderPath?: string | null;
  modName?: string | null;
  collectionId?: string | null;
  collectionName?: string | null;
  onClose: () => void;
}

const KEY_PRESETS: Array<{ value: string; label: string }> = [
  { value: '\\', label: '\\ (Backslash)' },
  { value: 'F9', label: 'F9' },
  { value: 'CTRL+L', label: 'CTRL+L' },
  { value: 'PAUSE', label: 'PAUSE' },
];

function toDisplayKey(rawKey: string | null | undefined): string {
  const trimmed = (rawKey ?? '').trim();
  if (!trimmed || trimmed.toUpperCase() === 'VK_OEM_5') return '\\';
  return trimmed;
}

export function SwapLockDialog({
  open,
  gameId,
  folderPath = null,
  modName = null,
  collectionId = null,
  collectionName = null,
  onClose,
}: SwapLockDialogProps) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);
  const [status, setStatus] = useState<SwapLockStatusDto | null>(null);
  const [toggleKey, setToggleKey] = useState('\\');
  const [filter, setFilter] = useState<SwapLockKeyFilter>('gameplay_colliding');
  const [hudNotice, setHudNotice] = useState(true);
  const [isLoading, setIsLoading] = useState(false);
  const [isSubmitting, setIsSubmitting] = useState(false);

  useDialogSync(dialogRef, open);

  useEffect(() => {
    if (!open || !gameId) {
      setStatus(null);
      return;
    }
    let cancelled = false;
    setIsLoading(true);
    commands
      .getSwaplockStatusCmd(gameId, folderPath ?? null, collectionId ?? null)
      .then((res) => {
        if (cancelled) return;
        setStatus(res);
        setToggleKey(toDisplayKey(res.toggle_key));
        setHudNotice(res.can_hud_notice ? (res.helper_exists ? res.hud_notice : true) : false);
      })
      .catch((error) => {
        if (!cancelled) {
          toast.error(formatAppError(error));
          onCloseRef.current();
        }
      })
      .finally(() => {
        if (!cancelled) setIsLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, gameId, folderPath, collectionId]);

  const handleRequestClose = () => {
    if (!isSubmitting) onCloseRef.current();
  };

  const invalidateAfterChange = () => {
    const keys: Array<readonly unknown[]> = [['modPreferences']];
    if (collectionId) {
      keys.push(['collections'], ['collectionPreview']);
    }
    void publishQueryInvalidations(queryClient, keys, 'active');
    void publishQueryScopes(queryClient, ['previewDetails'], 'active');
  };

  const handleApply = async () => {
    if (!gameId || isSubmitting) return;
    setIsSubmitting(true);
    try {
      const report = await commands.applySwaplockCmd(
        gameId,
        folderPath ?? null,
        collectionId ?? null,
        {
          toggle_key: toggleKey.trim() || 'VK_OEM_5',
          filter,
          hud_notice: hudNotice && Boolean(status?.can_hud_notice),
        },
      );
      invalidateAfterChange();
      toast.success(
        t('preview:preferences.swaplock_apply_done', {
          sections: report.processed_sections,
          mods: report.affected_mods,
          skipped: report.skipped_non_colliding_sections,
        }),
      );
      onClose();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsSubmitting(false);
    }
  };

  const handleUnlock = async () => {
    if (!gameId || isSubmitting) return;
    setIsSubmitting(true);
    try {
      const report = await commands.unlockSwaplockCmd(
        gameId,
        folderPath ?? null,
        collectionId ?? null,
      );
      invalidateAfterChange();
      toast.info(
        t('preview:preferences.swaplock_unlock_done', {
          sections: report.unlocked_sections,
          mods: report.affected_mods,
        }),
      );
      onClose();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsSubmitting(false);
    }
  };

  const showUnlock =
    Boolean(status) &&
    ((status?.locked_sections ?? 0) > 0 ||
      (!folderPath && !collectionId && Boolean(status?.helper_exists)));

  return (
    <dialog
      ref={dialogRef}
      className="modal"
      aria-labelledby="swaplock-dialog-title"
      onCancel={(e) => {
        e.preventDefault();
        handleRequestClose();
      }}
      onClose={handleRequestClose}
    >
      <div className="modal-box max-w-md border border-base-content/10 bg-base-200/95">
        <div className="flex items-center gap-2">
          <Lock size={18} className="text-primary" aria-hidden="true" />
          <h3 id="swaplock-dialog-title" className="text-base font-bold">
            {modName
              ? t('preview:preferences.swaplock_title_mod', { name: modName })
              : collectionName
                ? t('preview:preferences.swaplock_title_collection', { name: collectionName })
                : t('preview:preferences.swaplock_title')}
          </h3>
        </div>
        <p className="mt-1 text-xs text-base-content/70">
          {t('preview:preferences.swaplock_desc')}
        </p>

        <div className="mt-4 space-y-3 text-sm">
          {isLoading ? (
            <div className="flex items-center gap-2 py-4 text-sm text-base-content/75">
              <LoaderCircle size={16} className="animate-spin text-primary" />
              <span>{t('preview:preferences.swaplock_loading')}</span>
            </div>
          ) : status ? (
            <>
              <div className="flex items-center justify-between rounded-lg border border-base-content/10 bg-base-300/50 px-3 py-2 text-xs">
                <span className="text-base-content/80">
                  {status.locked_sections > 0
                    ? t('preview:preferences.swaplock_status_locked', {
                        sections: status.locked_sections,
                        mods: status.locked_mods,
                      })
                    : t('preview:preferences.swaplock_status_unlocked')}
                </span>
                <span
                  className={`badge badge-xs ${status.locked_sections > 0 ? 'badge-warning' : 'badge-ghost'}`}
                >
                  {status.locked_sections > 0
                    ? t('preview:preferences.swaplock_badge_locked')
                    : t('preview:preferences.swaplock_badge_unlocked')}
                </span>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="swaplock-master-key-input"
                  className="block text-xs font-medium text-base-content/85"
                >
                  {t('preview:preferences.swaplock_key_label')}
                </label>
                <input
                  id="swaplock-master-key-input"
                  type="text"
                  className="input input-bordered input-sm w-full font-mono"
                  value={toggleKey}
                  onChange={(e) => setToggleKey(e.target.value)}
                  placeholder="\ or CTRL+L"
                />
                <div className="flex flex-wrap gap-1">
                  {KEY_PRESETS.map((preset) => (
                    <button
                      key={preset.value}
                      type="button"
                      className={`btn btn-xs font-mono ${
                        toDisplayKey(toggleKey).toUpperCase() === preset.value
                          ? 'btn-primary'
                          : 'btn-ghost'
                      }`}
                      onClick={() => setToggleKey(preset.value)}
                    >
                      {preset.label}
                    </button>
                  ))}
                </div>
              </div>

              <details className="rounded-lg border border-base-content/10 bg-base-100/35 px-3 py-2 text-xs">
                <summary className="cursor-pointer select-none font-medium text-base-content/80">
                  {t('preview:preferences.swaplock_advanced_summary', {
                    scope:
                      filter === 'gameplay_colliding'
                        ? t('preview:preferences.swaplock_filter_gameplay')
                        : t('preview:preferences.swaplock_filter_all'),
                  })}
                </summary>
                <div className="mt-2.5 space-y-2.5">
                  <div className="space-y-1.5">
                    <span className="block text-xs font-medium text-base-content/85">
                      {t('preview:preferences.swaplock_filter_label')}
                    </span>
                    <label className="flex cursor-pointer items-start gap-2 rounded-lg border border-base-content/10 bg-base-100/40 p-2 text-xs">
                      <input
                        type="radio"
                        name="swaplock-filter"
                        className="radio radio-primary radio-xs mt-0.5"
                        checked={filter === 'gameplay_colliding'}
                        onChange={() => setFilter('gameplay_colliding')}
                      />
                      <div>
                        <div className="font-medium text-base-content/90">
                          {t('preview:preferences.swaplock_filter_gameplay')}
                        </div>
                        <div className="text-[11px] text-base-content/60">
                          {t('preview:preferences.swaplock_filter_gameplay_hint')}
                        </div>
                      </div>
                    </label>
                    <label className="flex cursor-pointer items-start gap-2 rounded-lg border border-base-content/10 bg-base-100/40 p-2 text-xs">
                      <input
                        type="radio"
                        name="swaplock-filter"
                        className="radio radio-primary radio-xs mt-0.5"
                        checked={filter === 'all'}
                        onChange={() => setFilter('all')}
                      />
                      <div>
                        <div className="font-medium text-base-content/90">
                          {t('preview:preferences.swaplock_filter_all')}
                        </div>
                        <div className="text-[11px] text-base-content/60">
                          {t('preview:preferences.swaplock_filter_all_hint')}
                        </div>
                      </div>
                    </label>
                  </div>

                  <label
                    className={`flex items-start gap-2 text-xs ${
                      status.can_hud_notice ? 'cursor-pointer' : 'cursor-not-allowed opacity-55'
                    }`}
                  >
                    <input
                      type="checkbox"
                      className="checkbox checkbox-primary checkbox-xs mt-0.5"
                      disabled={!status.can_hud_notice}
                      checked={hudNotice && status.can_hud_notice}
                      onChange={(e) => setHudNotice(e.target.checked)}
                    />
                    <div>
                      <div className="font-medium text-base-content/90">
                        {t('preview:preferences.swaplock_hud_label')}
                      </div>
                      <div className="text-[11px] text-base-content/60">
                        {status.can_hud_notice
                          ? t('preview:preferences.swaplock_hud_hint')
                          : t('preview:preferences.swaplock_hud_unavailable')}
                      </div>
                    </div>
                  </label>
                </div>
              </details>
            </>
          ) : null}
        </div>

        <div className="modal-action">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={isSubmitting}
            onClick={handleRequestClose}
          >
            {t('common:close', 'Close')}
          </button>
          {showUnlock && (
            <button
              type="button"
              className="btn btn-outline btn-sm gap-1.5"
              disabled={isSubmitting}
              onClick={() => void handleUnlock()}
            >
              <Unlock size={14} />
              <span>{t('preview:preferences.swaplock_unlock_btn')}</span>
            </button>
          )}
          <button
            type="button"
            className="btn btn-primary btn-sm gap-1.5"
            disabled={isLoading || isSubmitting}
            onClick={() => void handleApply()}
          >
            {isSubmitting ? (
              <LoaderCircle size={14} className="animate-spin" />
            ) : (
              <Lock size={14} />
            )}
            <span>{t('preview:preferences.swaplock_apply_btn')}</span>
          </button>
        </div>
      </div>
    </dialog>
  );
}
