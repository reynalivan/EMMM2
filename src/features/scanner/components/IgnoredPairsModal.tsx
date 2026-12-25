import React, { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  useIgnoredPairs,
  useRecoverAllIgnoredPairs,
  useRemoveIgnoredPair,
} from '../hooks/useDedup';
import { X, RefreshCw, Search } from 'lucide-react';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface IgnoredPairsModalProps {
  gameId: string;
  onClose: () => void;
}

export const IgnoredPairsModal: React.FC<IgnoredPairsModalProps> = ({ gameId, onClose }) => {
  const { t, i18n } = useTranslation(['scanner']);
  const { data: ignoredPairs, isLoading } = useIgnoredPairs(gameId);
  const { mutate: recoverPair, isPending: isRecovering } = useRemoveIgnoredPair();
  const { mutate: recoverAll, isPending: isRecoveringAll } = useRecoverAllIgnoredPairs();
  const [searchQuery, setSearchQuery] = useState('');
  const dialogRef = useRef<HTMLDialogElement>(null);
  useDialogSync(dialogRef, true);

  const filteredPairs = useMemo(() => {
    const pairs = ignoredPairs ?? [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return pairs;
    return pairs.filter(
      (pair) =>
        pair.folderAName.toLowerCase().includes(q) ||
        pair.folderBName.toLowerCase().includes(q) ||
        pair.folderAId.toLowerCase().includes(q) ||
        pair.folderBId.toLowerCase().includes(q),
    );
  }, [ignoredPairs, searchQuery]);

  const formatDate = (dateStr: string) => {
    try {
      const date = new Date(dateStr);
      const dateLocale =
        i18n.language === 'id'
          ? 'id-ID'
          : i18n.language === 'zh'
            ? 'zh-CN'
            : i18n.language === 'ko'
              ? 'ko-KR'
              : i18n.language === 'ja'
                ? 'ja-JP'
                : 'en-US';
      return new Intl.DateTimeFormat(dateLocale, {
        month: 'short',
        day: '2-digit',
        year: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }).format(date);
    } catch {
      return dateStr;
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-labelledby="ignored-pairs-title"
      onClose={onClose}
    >
      <div className="modal-box max-w-4xl border border-base-content/10 bg-base-100 shadow-none">
        <div className="flex items-center justify-between mb-6">
          <div>
            <h3 id="ignored-pairs-title" className="flex items-center gap-2 text-base font-medium">
              <span>{t('scanner:ignored_pairs.title_primary')}</span>{' '}
              {t('scanner:ignored_pairs.title', { primary: '' }).trim()}
            </h3>
            <p className="text-sm text-base-content/60 mt-1">
              {t('scanner:ignored_pairs.description')}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-ghost btn-circle"
            aria-label={t('common:actions.close')}
            onClick={onClose}
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        {ignoredPairs && ignoredPairs.length > 0 && (
          <div className="mb-4">
            <label className="input input-sm input-bordered flex items-center gap-2 w-full sm:max-w-xs">
              <Search className="w-3.5 h-3.5 opacity-60 shrink-0" />
              <input
                type="search"
                className="grow"
                value={searchQuery}
                onChange={(event) => setSearchQuery(event.target.value)}
                placeholder={t('scanner:ignored_pairs.search_placeholder')}
              />
            </label>
          </div>
        )}

        <div className="overflow-x-auto min-h-75 max-h-[60vh]">
          {isLoading ? (
            <div className="flex flex-col items-center justify-center py-20 gap-4">
              <span className="loading loading-spinner loading-lg text-primary"></span>
              <p className="text-sm text-base-content/60">{t('scanner:ignored_pairs.loading')}</p>
            </div>
          ) : filteredPairs.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-20 text-center bg-base-200/50 rounded-xl border border-dashed border-base-content/20">
              <p className="text-lg font-medium text-muted">
                {t('scanner:ignored_pairs.no_results')}
              </p>
              <p className="mt-1 text-sm text-base-content/65">
                {t('scanner:ignored_pairs.no_results_desc')}
              </p>
            </div>
          ) : (
            <table className="table table-sm table-zebra w-full border-separate border-spacing-y-1">
              <thead>
                <tr className="bg-base-200/50">
                  <th className="rounded-l-lg py-3">{t('scanner:ignored_pairs.table.mod_a')}</th>
                  <th className="py-3">{t('scanner:ignored_pairs.table.mod_b')}</th>
                  <th className="py-3">{t('scanner:ignored_pairs.table.reason')}</th>
                  <th className="py-3">{t('scanner:ignored_pairs.table.ignored_at')}</th>
                  <th className="rounded-r-lg py-3 text-right">
                    {t('scanner:ignored_pairs.table.action')}
                  </th>
                </tr>
              </thead>
              <tbody>
                {filteredPairs.map((pair) => (
                  <tr key={pair.id} className="hover:bg-primary/5 transition-colors group">
                    <td className="max-w-56" title={pair.folderAId}>
                      <div className="truncate font-medium">{pair.folderAName}</div>
                    </td>
                    <td className="max-w-56" title={pair.folderBId}>
                      <div className="truncate font-medium">{pair.folderBName}</div>
                    </td>
                    <td>
                      <span className="badge badge-ghost badge-sm border-base-content/10 opacity-70">
                        {pair.reason}
                      </span>
                    </td>
                    <td className="text-xs opacity-60">{formatDate(pair.ignoredAt)}</td>
                    <td className="text-right">
                      <button
                        type="button"
                        className="btn btn-xs btn-outline btn-primary opacity-70 transition-opacity hover:opacity-100 focus-visible:opacity-100"
                        onClick={() => recoverPair(pair.id)}
                        disabled={isRecovering || isRecoveringAll}
                      >
                        {isRecovering ? (
                          <span className="loading loading-spinner loading-xs"></span>
                        ) : (
                          <>
                            <RefreshCw className="w-3 h-3 mr-1" />
                            {t('scanner:ignored_pairs.action_recover')}
                          </>
                        )}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>

        <div className="modal-action mt-8 pt-4 border-t border-base-content/5 flex items-center justify-between gap-2">
          <div>
            {ignoredPairs && ignoredPairs.length > 0 && (
              <button
                type="button"
                className="btn btn-outline btn-sm gap-1.5"
                disabled={isRecovering || isRecoveringAll}
                onClick={() => recoverAll(ignoredPairs.map((p) => p.id))}
              >
                {isRecoveringAll ? (
                  <span className="loading loading-spinner loading-xs" />
                ) : (
                  <RefreshCw className="w-3.5 h-3.5" />
                )}
                {t('scanner:ignored_pairs.recover_all', { count: ignoredPairs.length })}
              </button>
            )}
          </div>
          <button className="btn btn-primary btn-sm px-6" onClick={onClose}>
            {t('scanner:ignored_pairs.action_close')}
          </button>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop bg-overlay-mask">
        <button onClick={onClose}>{t('scanner:ignored_pairs.action_close')}</button>
      </form>
    </dialog>
  );
};
