import { History, Lock, MoreHorizontal, RotateCcw } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

interface PreferencesMoreMenuProps {
  gameId: string | null;
  hasUserIniOverrides: boolean;
  hasOrigBackup?: boolean;
  isSaving: boolean;
  onOpenSwapLock: () => void;
  onRequestRestoreOriginal?: () => void;
  onRequestResetDefaults: () => void;
}

export function PreferencesMoreMenu({
  gameId,
  hasUserIniOverrides,
  hasOrigBackup = false,
  isSaving,
  onOpenSwapLock,
  onRequestRestoreOriginal,
  onRequestResetDefaults,
}: PreferencesMoreMenuProps) {
  const { t } = useTranslation(['preview']);
  const [open, setOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const handleOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener('mousedown', handleOutside);
    return () => document.removeEventListener('mousedown', handleOutside);
  }, [open]);

  const closeAnd = (fn: () => void) => {
    setOpen(false);
    fn();
  };

  return (
    <div ref={menuRef} className="relative">
      <button
        type="button"
        aria-label={t('preview:preferences.more_actions')}
        aria-expanded={open}
        aria-haspopup="menu"
        disabled={isSaving}
        onClick={() => setOpen((current) => !current)}
        className="btn btn-ghost btn-xs gap-1"
      >
        <MoreHorizontal size={13} />
        <span>{t('preview:preferences.more_actions')}</span>
      </button>
      {open && (
        <div
          role="menu"
          className="absolute right-0 top-full z-30 mt-1 w-56 rounded-xl border border-base-content/15 bg-base-100 p-1 shadow-xl"
        >
          {gameId && (
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-base-content/8"
              disabled={isSaving}
              onClick={() => closeAnd(onOpenSwapLock)}
              title={t('preview:preferences.swaplock_desc')}
            >
              <Lock size={12} />
              <span>{t('preview:preferences.swaplock_btn')}</span>
            </button>
          )}
          {hasOrigBackup && onRequestRestoreOriginal && (
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-base-content/8"
              disabled={isSaving}
              onClick={() => closeAnd(onRequestRestoreOriginal)}
              title={t('preview:preferences.restore_orig_hint')}
            >
              <History size={12} />
              <span>{t('preview:preferences.restore_orig')}</span>
            </button>
          )}
          {hasUserIniOverrides && (
            <button
              type="button"
              role="menuitem"
              className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-warning hover:bg-base-content/8"
              disabled={isSaving}
              onClick={() => closeAnd(onRequestResetDefaults)}
              title={t('preview:preferences.reset_defaults_hint')}
            >
              <RotateCcw size={12} />
              <span>{t('preview:preferences.reset_defaults')}</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}
