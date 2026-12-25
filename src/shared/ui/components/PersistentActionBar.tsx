import { useState } from 'react';
import { AlertCircle, AlertTriangle, Info, Loader2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  useActionBarStore,
  type PersistentActionNotice,
  type PersistentActionTone,
} from '@/shared/model/actionBarStore';

const TONE_CLASSES: Record<PersistentActionTone, string> = {
  info: 'border-info/40 bg-info/15 text-info-content',
  warning: 'border-warning/40 bg-warning/15 text-base-content',
  error: 'border-error/40 bg-error/15 text-base-content',
};

const TONE_ICONS: Record<PersistentActionTone, React.ReactNode> = {
  info: <Info size={16} className="shrink-0 text-info" />,
  warning: <AlertTriangle size={16} className="shrink-0 text-warning" />,
  error: <AlertCircle size={16} className="shrink-0 text-error" />,
};

export function PersistentActionBar() {
  const notices = useActionBarStore((state) => state.notices);
  const removeNotice = useActionBarStore((state) => state.removeNotice);
  const { t } = useTranslation('common');

  if (notices.length === 0) return null;

  return (
    <div
      className="pointer-events-none fixed inset-x-0 bottom-3 z-40 flex flex-col items-center gap-2 px-4"
      aria-live="polite"
    >
      {notices.map((notice) => (
        <PersistentActionBarItem
          key={notice.id}
          notice={notice}
          dismissLabel={t('actions.dismiss')}
          onDismiss={() => removeNotice(notice.id)}
        />
      ))}
    </div>
  );
}

function PersistentActionBarItem({
  notice,
  dismissLabel,
  onDismiss,
}: {
  notice: PersistentActionNotice;
  dismissLabel: string;
  onDismiss: () => void;
}) {
  const [busy, setBusy] = useState(false);

  const handleAction = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await notice.onAction();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      role={notice.tone === 'error' ? 'alert' : 'status'}
      className={`pointer-events-auto flex w-full max-w-2xl items-center justify-between gap-3 rounded-xl border px-3.5 py-2 shadow-md backdrop-blur-md ${TONE_CLASSES[notice.tone]}`}
    >
      <div className="flex min-w-0 items-center gap-2.5">
        {TONE_ICONS[notice.tone]}
        <span className="min-w-0 break-words text-xs font-medium">{notice.message}</span>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleAction()}
          className="btn btn-primary btn-xs gap-1.5"
        >
          {busy && <Loader2 size={12} className="animate-spin" />}
          {notice.actionLabel}
        </button>
        {notice.dismissible !== false && (
          <button
            type="button"
            disabled={busy}
            aria-label={dismissLabel}
            onClick={onDismiss}
            className="btn btn-ghost btn-xs btn-circle"
          >
            <X size={13} />
          </button>
        )}
      </div>
    </div>
  );
}
