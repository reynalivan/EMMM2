import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands, type WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { normalizePathSlashes } from '@/shared/lib/pathKey';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { AppModal } from '@/shared/ui/components/ui/AppModal';

interface ReplaceMissingModModalProps {
  gameId: string;
  missingPath: string;
  displayName: string;
  existingMemberPaths?: readonly string[];
  isSubmitting: boolean;
  onClose: () => void;
  onConfirm: (newModId: string) => void;
}

const normalizePathKey = (value: string) =>
  normalizePathSlashes(value)
    .replace(/\/+/g, '/')
    .replace(/^DISABLED\s+/i, '')
    .toLowerCase();

export function ReplaceMissingModModal({
  gameId,
  missingPath,
  displayName,
  existingMemberPaths = [],
  isSubmitting,
  onClose,
  onConfirm,
}: ReplaceMissingModModalProps) {
  const { t } = useTranslation(['collections', 'common']);
  const [candidates, setCandidates] = useState<WorkspaceExplorerNode[]>([]);
  const [loading, setLoading] = useState(true);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [selectedModId, setSelectedModId] = useState('');
  const [searchAllObjects, setSearchAllObjects] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [debouncedSearchQuery, setDebouncedSearchQuery] = useState('');
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const requestSeqRef = useRef(0);

  const objectSegment = missingPath.split(/[/\\]/).filter(Boolean)[0] ?? null;

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedSearchQuery(searchQuery);
    }, 200);
    return () => {
      window.clearTimeout(timer);
    };
  }, [searchQuery]);

  useEffect(() => {
    return () => {
      requestSeqRef.current += 1;
    };
  }, []);

  const fetchCandidates = useCallback(
    async (cursor: string | null, append: boolean) => {
      const seq = ++requestSeqRef.current;
      setLoading(true);
      setErrorMessage(null);
      try {
        const page = await commands.getWorkspaceExplorerPage({
          query: {
            game_id: gameId,
            explorer_sub_path: searchAllObjects ? null : objectSegment,
            search_query: debouncedSearchQuery.trim() || null,
            sort_field: 'name',
            sort_order: 'asc',
            safety_filter: 'all',
          },
          cursor,
          page_size: 100,
        });
        if (requestSeqRef.current !== seq) return;
        const existingSet = new Set(existingMemberPaths.map(normalizePathKey));
        const filtered = page.items.filter((item) => {
          if (!item.id) return false;
          const relKey = normalizePathKey(item.path);
          return !existingSet.has(relKey);
        });
        setNextCursor(page.next_cursor ?? null);
        setCandidates((prev) => {
          const nextList = append ? [...prev, ...filtered] : filtered;
          const seen = new Set<string>();
          return nextList.filter((item) => {
            if (!item.id || seen.has(item.id)) return false;
            seen.add(item.id);
            return true;
          });
        });
        if (!append) {
          setSelectedModId(filtered[0]?.id ?? '');
        }
      } catch (err) {
        if (requestSeqRef.current !== seq) return;
        if (!append) {
          setCandidates([]);
          setSelectedModId('');
        }
        setErrorMessage(formatAppError(err));
      } finally {
        if (requestSeqRef.current === seq) {
          setLoading(false);
        }
      }
    },
    [existingMemberPaths, gameId, objectSegment, searchAllObjects, debouncedSearchQuery],
  );

  useEffect(() => {
    void fetchCandidates(null, false);
  }, [fetchCandidates]);

  return (
    <AppModal
      open
      size="xs"
      portalTarget="body"
      disableClose={isSubmitting}
      onClose={onClose}
      title={t('collections:preview.replace_missing_title', 'Replace missing mod')}
      description={t('collections:preview.replace_missing_desc', {
        name: displayName,
        defaultValue: `Choose an installed mod to replace "${displayName}" in this collection.`,
      })}
      footerClassName="flex items-center justify-end gap-2 border-t border-base-content/10 bg-base-200/30 px-4 py-3 sm:px-5"
      footer={
        <>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={onClose}
            disabled={isSubmitting}
          >
            {t('common:actions.cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={loading || isSubmitting || !selectedModId}
            onClick={() => onConfirm(selectedModId)}
          >
            {isSubmitting ? (
              <span className="loading loading-spinner loading-xs" />
            ) : (
              t('collections:preview.replace_missing_submit', 'Replace member')
            )}
          </button>
        </>
      }
    >
      <p className="truncate text-xs text-base-content/60" title={formatWindowsPath(missingPath)}>
        {missingPath
          .replace(/[\\/]+$/, '')
          .split(/[\\/]/)
          .pop() || missingPath}
      </p>

      <div className="mt-3 flex items-center gap-2">
        <input
          type="text"
          className="input input-bordered input-xs flex-1"
          value={searchQuery}
          onChange={(event) => setSearchQuery(event.target.value)}
          placeholder={t('common:actions.search', 'Search...')}
        />
        <label className="flex cursor-pointer items-center gap-1 text-[11px] text-base-content/75 whitespace-nowrap">
          <input
            type="checkbox"
            className="checkbox checkbox-xs"
            checked={searchAllObjects}
            onChange={(event) => setSearchAllObjects(event.target.checked)}
          />
          {t('common:filters.all', 'All')}
        </label>
      </div>

      <div className="mt-3">
        {errorMessage && (
          <div role="alert" className="alert alert-error mb-2 py-1.5 text-xs">
            <span>{errorMessage}</span>
          </div>
        )}
        {loading && candidates.length === 0 ? (
          <div className="flex justify-center py-4">
            <span className="loading loading-spinner loading-sm" />
          </div>
        ) : candidates.length === 0 && !errorMessage ? (
          <p className="py-2 text-xs text-base-content/60">
            {t(
              'collections:preview.replace_missing_empty',
              'No installed mods available for replacement.',
            )}
          </p>
        ) : candidates.length > 0 ? (
          <div className="space-y-2">
            <label className="form-control w-full">
              <span className="label-text mb-1 text-xs">
                {t('collections:preview.replace_missing_select', 'Replacement mod')}
              </span>
              <select
                className="select select-bordered select-sm w-full"
                value={selectedModId}
                onChange={(e) => setSelectedModId(e.target.value)}
                disabled={isSubmitting || loading}
              >
                {candidates.map((mod) => (
                  <option key={mod.id ?? mod.path} value={mod.id ?? ''}>
                    {mod.display_name || mod.name}
                  </option>
                ))}
              </select>
            </label>
            {nextCursor && (
              <button
                type="button"
                className="btn btn-ghost btn-xs w-full"
                disabled={loading}
                onClick={() => void fetchCandidates(nextCursor, true)}
              >
                {loading ? (
                  <span className="loading loading-spinner loading-xs" />
                ) : (
                  t('common:actions.load_more', 'Load more')
                )}
              </button>
            )}
          </div>
        ) : null}
      </div>
    </AppModal>
  );
}
