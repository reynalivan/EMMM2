import { Lock, RotateCcw, ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CollectionRevisionSummary } from '@/shared/api/tauri/bindings';
import { formatRelativeTime } from '@/features/history';

export interface RevisionsTabProps {
  revisions: CollectionRevisionSummary[];
  isSafeModeActive: boolean;
  onRestore: (revision: CollectionRevisionSummary) => void;
}

export function RevisionsTab({ revisions, isSafeModeActive, onRestore }: RevisionsTabProps) {
  const { t, i18n } = useTranslation('history');

  if (revisions.length === 0) {
    return (
      <p className="rounded-lg border border-dashed border-base-content/15 p-5 text-center text-xs text-base-content/60">
        {t('revisions.empty')}
      </p>
    );
  }

  return (
    <ul className="divide-y divide-base-content/10 rounded-lg border border-base-content/10">
      {revisions.map((rev) => {
        const masked = isSafeModeActive && !rev.is_safe;
        return (
          <li
            key={rev.id}
            className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-base-200/40"
          >
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="truncate text-sm font-medium text-base-content">
                  {masked ? t('preview.safe_mode_masked') : rev.name}
                </span>
                {masked && <ShieldAlert size={13} className="shrink-0 text-warning" />}
                {rev.is_locked && (
                  <span className="badge badge-warning badge-xs gap-1">
                    <Lock size={10} />
                    {t('revisions.locked')}
                  </span>
                )}
              </div>
              <p className="text-xs text-base-content/60" title={rev.created_at}>
                {t(`revision_kinds.${rev.revision_kind}`, { defaultValue: rev.revision_kind })} ·{' '}
                {formatRelativeTime(rev.created_at, i18n?.language)} ·{' '}
                {t('activity.items_count', { count: rev.display_mod_count })}
              </p>
            </div>
            <button
              type="button"
              className="btn btn-outline btn-xs gap-1"
              disabled={rev.is_locked || masked}
              title={rev.is_locked ? t('revisions.unlock_hint') : undefined}
              onClick={() => onRestore(rev)}
            >
              <RotateCcw size={12} />
              {t('actions.restore')}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
