import { useState } from 'react';
import { Bookmark, Pin, PinOff, Plus, RotateCcw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ActionCheckpointSummary } from '@/shared/api/tauri/bindings';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { defaultRestorePointLabel, formatRelativeTime } from '@/features/history';

export interface CheckpointsTabProps {
  checkpoints: ActionCheckpointSummary[];
  checkpointLabel: string;
  onLabelChange: (value: string) => void;
  onCreate: () => void;
  onRequestRestore: (checkpointId: string) => void;
  onDelete: (checkpointId: string) => void;
  onTogglePin?: (checkpointId: string, pinned: boolean) => void;
}

export function CheckpointsTab({
  checkpoints,
  checkpointLabel,
  onLabelChange,
  onCreate,
  onRequestRestore,
  onDelete,
  onTogglePin,
}: CheckpointsTabProps) {
  const { t, i18n } = useTranslation('history');
  const [creating, setCreating] = useState(false);

  const openCreator = () => {
    if (!checkpointLabel.trim()) {
      onLabelChange(
        t('checkpoints.default_label', {
          date: defaultRestorePointLabel(i18n?.language),
        }),
      );
    }
    setCreating(true);
  };

  const submitCreate = () => {
    if (!checkpointLabel.trim()) return;
    onCreate();
    setCreating(false);
  };

  return (
    <section className="rounded-xl border border-base-content/10 bg-base-100 p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="flex items-center gap-2 text-sm font-semibold text-base-content">
            <Bookmark size={16} className="text-primary" aria-hidden="true" />
            {t('checkpoints.title')}
          </h2>
          <p className="mt-0.5 text-xs text-base-content/65">{t('checkpoints.desc')}</p>
        </div>
        {!creating && (
          <button type="button" className="btn btn-primary btn-sm gap-1.5" onClick={openCreator}>
            <Plus size={14} />
            {t('actions.new_checkpoint')}
          </button>
        )}
      </div>

      {creating && (
        <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-base-200/60 p-2.5">
          <input
            type="text"
            autoFocus
            className="input input-bordered input-sm min-w-52 flex-1"
            placeholder={t('checkpoints.label_placeholder')}
            value={checkpointLabel}
            onChange={(e) => onLabelChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') submitCreate();
              if (e.key === 'Escape') setCreating(false);
            }}
          />
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={!checkpointLabel.trim()}
            onClick={submitCreate}
          >
            {t('actions.create_checkpoint')}
          </button>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => setCreating(false)}>
            {t('actions.cancel')}
          </button>
        </div>
      )}

      {checkpoints.length === 0 ? (
        <p className="mt-4 rounded-lg border border-dashed border-base-content/15 p-6 text-center text-xs text-base-content/60">
          {t('checkpoints.empty')}
        </p>
      ) : (
        <ul className="mt-3 divide-y divide-base-content/10 rounded-lg border border-base-content/10">
          {checkpoints.map((cp) => (
            <li
              key={cp.id}
              className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-base-200/40"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="truncate text-sm font-medium text-base-content">{cp.label}</span>
                  {cp.is_pinned && (
                    <span className="badge badge-primary badge-xs">{t('checkpoints.pinned')}</span>
                  )}
                </div>
                <p
                  className="text-xs text-base-content/60"
                  title={`${cp.created_at} · ${t('checkpoints.meta_detail', {
                    mods: cp.mod_count,
                    objects: cp.object_count,
                    collections: cp.collection_count,
                    size: formatBytes(cp.size_bytes),
                  })}`}
                >
                  {formatRelativeTime(cp.created_at, i18n?.language)} ·{' '}
                  {t('checkpoints.meta', { mods: cp.mod_count })}
                </p>
              </div>
              <div className="flex items-center gap-1.5">
                {onTogglePin && (
                  <button
                    type="button"
                    className={`btn btn-ghost btn-xs btn-square ${cp.is_pinned ? 'text-primary' : 'text-base-content/55 hover:text-primary'}`}
                    onClick={() => onTogglePin(cp.id, !cp.is_pinned)}
                    aria-label={t(cp.is_pinned ? 'actions.unpin' : 'actions.pin')}
                    title={t(cp.is_pinned ? 'actions.unpin' : 'actions.pin')}
                  >
                    {cp.is_pinned ? <PinOff size={14} /> : <Pin size={14} />}
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-outline btn-xs gap-1"
                  onClick={() => onRequestRestore(cp.id)}
                >
                  <RotateCcw size={12} />
                  {t('actions.restore')}
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square text-base-content/55 hover:text-error"
                  onClick={() => onDelete(cp.id)}
                  aria-label={t('actions.delete')}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
