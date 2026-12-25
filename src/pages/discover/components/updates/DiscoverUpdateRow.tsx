import { ArrowUpCircle, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ModUpdateCheckDto } from '@/shared/api/tauri/bindings';
import { formatBytes } from '@/shared/lib/utils/formatters';
import type { BatchItemState } from './useDiscoverBatchUpdates';

interface DiscoverUpdateRowProps {
  item: ModUpdateCheckDto;
  state?: BatchItemState;
  selectedFileId?: number;
  isRunningBatch: boolean;
  retryingId: string | null;
  isOffline: boolean;
  onSelectFile: (modId: string, fileId: number) => void;
  onUpdate: (modId: string, modName: string) => void;
}

export function DiscoverUpdateRow({
  item,
  state,
  selectedFileId,
  isRunningBatch,
  retryingId,
  isOffline,
  onSelectFile,
  onUpdate,
}: DiscoverUpdateRowProps) {
  const { t } = useTranslation('discover');
  const candidates = [...item.diff.changed, ...item.diff.added];
  const chosenFile = candidates.find((f) => f.file_id === selectedFileId) ?? candidates[0];
  const isBusy = state?.status === 'updating' || retryingId === item.mod_id;

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-base-content/10 bg-base-200 px-4 py-3 text-xs">
      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="truncate font-semibold text-base-content">{item.mod_name}</span>
          {item.remote_version && (
            <span className="badge badge-ghost badge-xs font-mono">
              {item.local_version ? `v${item.local_version.replace(/^v/i, '')} -> ` : ''}v
              {item.remote_version.replace(/^v/i, '')}
            </span>
          )}
          {state?.status === 'pending' && (
            <span className="badge badge-ghost badge-xs">{t('updates.status_pending')}</span>
          )}
          {isBusy && (
            <span className="badge badge-primary badge-xs gap-1">
              <Loader2 className="h-2.5 w-2.5 animate-spin" aria-hidden="true" />
              {t('updates.status_updating')}
            </span>
          )}
          {state?.status === 'done' && (
            <span className="badge badge-success badge-xs">{t('updates.status_done')}</span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-2 text-[11px] text-base-content/65">
          {candidates.length > 1 ? (
            <select
              aria-label={t('updates.select_file_label', { name: item.mod_name })}
              disabled={isRunningBatch || isBusy}
              value={chosenFile?.file_id ?? ''}
              onChange={(e) => {
                const val = Number(e.target.value);
                if (Number.isFinite(val) && val > 0) {
                  onSelectFile(item.mod_id, val);
                }
              }}
              className="select select-bordered select-xs max-w-xs font-mono text-[11px]"
            >
              {candidates.map((candidate) => (
                <option key={candidate.file_id} value={candidate.file_id}>
                  {candidate.file_name} ({formatBytes(candidate.filesize)})
                </option>
              ))}
            </select>
          ) : chosenFile ? (
            <span className="truncate font-mono">
              {chosenFile.file_name} ({formatBytes(chosenFile.filesize)})
            </span>
          ) : null}
        </div>
      </div>

      <button
        type="button"
        disabled={isRunningBatch || isBusy || isOffline}
        onClick={() => onUpdate(item.mod_id, item.mod_name)}
        className="btn btn-primary btn-xs shrink-0 gap-1"
      >
        {isBusy ? (
          <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
        ) : (
          <ArrowUpCircle className="h-3 w-3" aria-hidden="true" />
        )}
        <span>{t('updates.update_one')}</span>
      </button>
    </div>
  );
}
