'use no memo';

import { useMemo, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  ChevronDown,
  ChevronUp,
  LoaderCircle,
  Redo2,
  RotateCcw,
  Search,
  ShieldAlert,
  Undo2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  ActionHistoryEntry,
  ActionHistoryStep,
  HistoryCategory,
} from '@/shared/api/tauri/bindings';
import {
  formatRelativeTime,
  formatStepSummary,
  getDayGroupKey,
  HistoryCategoryIcon,
  type DayGroupKey,
} from '@/features/history';

const CATEGORY_FILTERS: Array<HistoryCategory | 'all'> = [
  'all',
  'move',
  'toggle',
  'collection',
  'classification',
  'import',
  'delete',
  'rename',
  'tooling',
  'backup',
];

type TimelineRow =
  | { kind: 'header'; key: string; group: DayGroupKey }
  | { kind: 'entry'; key: string; entry: ActionHistoryEntry };

export interface ActivityTabProps {
  entries: ActionHistoryEntry[];
  hasMore: boolean;
  loading: boolean;
  loadError?: string | null;
  onRetry?: () => void;
  undoingId: string | null;
  category: HistoryCategory | 'all';
  search: string;
  onlyUndoable: boolean;
  isSafeModeActive: boolean;
  expandedDetailId: string | null;
  detailSteps: ActionHistoryStep[];
  detailLoading: boolean;
  onCategoryChange: (cat: HistoryCategory | 'all') => void;
  onSearchChange: (value: string) => void;
  onOnlyUndoableChange: (checked: boolean) => void;
  onToggleDetails: (historyId: string) => void;
  onCloseDetails: () => void;
  onRequestUndo: (entry: ActionHistoryEntry) => void;
  onRequestRedo?: (entry: ActionHistoryEntry) => void;
  onRequestCheckpointRestore: (checkpointId: string) => void;
  onLoadMore: () => void;
}

export function ActivityTab({
  entries,
  hasMore,
  loading,
  loadError = null,
  onRetry,
  undoingId,
  category,
  search,
  onlyUndoable,
  isSafeModeActive,
  expandedDetailId,
  detailSteps,
  detailLoading,
  onCategoryChange,
  onSearchChange,
  onOnlyUndoableChange,
  onToggleDetails,
  onCloseDetails,
  onRequestUndo,
  onRequestRedo,
  onRequestCheckpointRestore,
  onLoadMore,
}: ActivityTabProps) {
  const { t, i18n } = useTranslation('history');
  const scrollRef = useRef<HTMLDivElement>(null);

  const rows = useMemo<TimelineRow[]>(() => {
    const out: TimelineRow[] = [];
    let lastGroup: DayGroupKey | null = null;
    for (const entry of entries) {
      const group = getDayGroupKey(entry.created_at);
      if (group !== lastGroup) {
        out.push({ kind: 'header', key: `hdr-${group}`, group });
        lastGroup = group;
      }
      out.push({ kind: 'entry', key: entry.id, entry });
    }
    return out;
  }, [entries]);

  // TanStack Virtual exposes imperative methods that React Compiler cannot safely memoize.
  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (index) => (rows[index]?.kind === 'header' ? 32 : 62),
    overscan: 10,
  });

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <div className="join shrink-0 rounded-lg bg-base-200/80 p-0.5">
          <button
            type="button"
            className={`btn btn-xs join-item border-0 ${onlyUndoable ? 'btn-primary' : 'btn-ghost'}`}
            aria-pressed={onlyUndoable}
            onClick={() => onOnlyUndoableChange(true)}
          >
            {t('filters.only_undoable')}
          </button>
          <button
            type="button"
            className={`btn btn-xs join-item border-0 ${!onlyUndoable ? 'btn-primary' : 'btn-ghost'}`}
            aria-pressed={!onlyUndoable}
            onClick={() => onOnlyUndoableChange(false)}
          >
            {t('filters.all_logs')}
          </button>
        </div>

        <label className="input input-bordered input-sm flex min-w-44 flex-1 items-center gap-2 sm:max-w-xs">
          <Search size={14} className="shrink-0 text-base-content/50" />
          <input
            type="text"
            className="w-full bg-transparent text-xs outline-none"
            placeholder={t('filters.search_placeholder')}
            value={search}
            onChange={(e) => onSearchChange(e.target.value)}
          />
        </label>

        <select
          className="select select-bordered select-sm text-xs"
          aria-label={t('filters.all')}
          value={category}
          onChange={(e) => onCategoryChange(e.target.value as HistoryCategory | 'all')}
        >
          {CATEGORY_FILTERS.map((cat) => (
            <option key={cat} value={cat}>
              {t(`filters.${cat}`)}
            </option>
          ))}
        </select>
      </div>

      <div
        ref={scrollRef}
        className="min-h-0 flex-1 overflow-y-auto rounded-xl border border-base-content/10 bg-base-100"
      >
        {loading && entries.length === 0 ? (
          <div
            role="status"
            className="flex items-center justify-center gap-2 p-10 text-xs text-base-content/60"
          >
            <LoaderCircle size={16} className="animate-spin" aria-hidden="true" />
            <span>{t('activity.details_loading')}</span>
          </div>
        ) : loadError && entries.length === 0 ? (
          <div
            role="alert"
            className="flex flex-col items-center gap-3 p-10 text-center text-xs text-error"
          >
            <p className="max-w-md break-words">{loadError}</p>
            {onRetry && (
              <button type="button" className="btn btn-error btn-outline btn-xs" onClick={onRetry}>
                {t('actions.refresh')}
              </button>
            )}
          </div>
        ) : entries.length === 0 ? (
          <div className="space-y-1 p-10 text-center">
            <p className="text-sm font-medium text-base-content/75">{t('activity.empty')}</p>
            {onlyUndoable && (
              <p className="text-xs text-base-content/55">{t('activity.empty_hint')}</p>
            )}
          </div>
        ) : (
          <div style={{ height: `${rowVirtualizer.getTotalSize()}px`, position: 'relative' }}>
            {rowVirtualizer.getVirtualItems().map((vItem) => {
              const row = rows[vItem.index];
              if (!row) return null;

              if (row.kind === 'header') {
                return (
                  <div
                    key={row.key}
                    style={{
                      position: 'absolute',
                      top: 0,
                      left: 0,
                      width: '100%',
                      transform: `translateY(${vItem.start}px)`,
                    }}
                    className="border-b border-base-content/10 bg-base-200/50 px-4 py-1.5 text-[11px] font-semibold text-base-content/65"
                  >
                    {t(`groups.${row.group}`)}
                  </div>
                );
              }

              const { entry } = row;
              const masked = isSafeModeActive && entry.contains_unsafe;
              const showStatusBadge =
                entry.status === 'undone' ||
                entry.status === 'failed' ||
                entry.status === 'unavailable' ||
                entry.status === 'superseded';
              const isUndoing = undoingId === entry.id;
              const canShowDetails = !masked && entry.item_count > 0;
              const relativeTime = formatRelativeTime(entry.created_at, i18n?.language);

              return (
                <div
                  key={row.key}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    transform: `translateY(${vItem.start}px)`,
                  }}
                  className="flex items-center justify-between gap-3 border-b border-base-content/10 px-4 py-2.5 text-sm transition-colors hover:bg-base-200/40"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    <HistoryCategoryIcon category={entry.category} status={entry.status} />

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span
                          className={`truncate font-medium ${
                            entry.status === 'undone'
                              ? 'text-base-content/55 line-through'
                              : 'text-base-content'
                          }`}
                        >
                          {masked ? t('preview.safe_mode_masked') : entry.summary_text}
                        </span>
                        {masked && <ShieldAlert size={13} className="shrink-0 text-warning" />}
                        {showStatusBadge && (
                          <span
                            className={`badge badge-xs shrink-0 ${
                              entry.status === 'failed'
                                ? 'badge-error badge-outline'
                                : 'badge-ghost'
                            }`}
                          >
                            {t(`status.${entry.status}`)}
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 flex items-center gap-1.5 text-[11px] text-base-content/55">
                        <span title={entry.created_at}>{relativeTime}</span>
                        {entry.item_count > 1 && (
                          <>
                            <span>·</span>
                            <span>{t('activity.items_count', { count: entry.item_count })}</span>
                          </>
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-1">
                    {canShowDetails && (
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs gap-1 text-base-content/65"
                        aria-expanded={expandedDetailId === entry.id}
                        onClick={() => onToggleDetails(entry.id)}
                      >
                        {expandedDetailId === entry.id ? (
                          <ChevronUp size={12} />
                        ) : (
                          <ChevronDown size={12} />
                        )}
                        {t('activity.details_toggle')}
                      </button>
                    )}
                    {entry.can_undo && entry.status === 'undoable' && !masked && (
                      <button
                        type="button"
                        className="btn btn-outline btn-xs shrink-0 gap-1"
                        disabled={isUndoing}
                        onClick={() => onRequestUndo(entry)}
                      >
                        {isUndoing ? (
                          <LoaderCircle size={12} className="animate-spin" />
                        ) : (
                          <Undo2 size={12} />
                        )}
                        {t('actions.undo')}
                      </button>
                    )}
                    {entry.status === 'undone' &&
                      !masked &&
                      entry.item_count > 0 &&
                      !entry.delegated_rollback_ref &&
                      onRequestRedo && (
                        <button
                          type="button"
                          className="btn btn-outline btn-xs shrink-0 gap-1"
                          disabled={isUndoing}
                          onClick={() => onRequestRedo(entry)}
                        >
                          {isUndoing ? (
                            <LoaderCircle size={12} className="animate-spin" />
                          ) : (
                            <Redo2 size={12} />
                          )}
                          {t('actions.redo')}
                        </button>
                      )}
                    {entry.checkpoint_id && entry.status === 'info_only' && entry.can_undo && (
                      <button
                        type="button"
                        className="btn btn-outline btn-xs shrink-0 gap-1"
                        onClick={() => {
                          if (entry.checkpoint_id) onRequestCheckpointRestore(entry.checkpoint_id);
                        }}
                      >
                        <RotateCcw size={12} />
                        {t('actions.restore')}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {hasMore && (
        <div className="flex justify-center">
          <button
            type="button"
            className="btn btn-ghost btn-xs"
            disabled={loading}
            onClick={onLoadMore}
          >
            {t('activity.load_more')}
          </button>
        </div>
      )}

      {expandedDetailId && (
        <div
          data-testid="history-detail-drawer"
          className="rounded-xl border border-base-content/10 bg-base-200/40 p-3 text-xs"
        >
          <div className="mb-1.5 flex items-center justify-between">
            <span className="font-semibold text-base-content/80">
              {t('activity.details_toggle')}
            </span>
            <button type="button" className="btn btn-ghost btn-xs" onClick={onCloseDetails}>
              {t('actions.cancel')}
            </button>
          </div>
          {detailLoading ? (
            <div className="text-base-content/60">{t('activity.details_loading')}</div>
          ) : detailSteps.length === 0 ? (
            <div className="text-base-content/60">{t('activity.details_empty')}</div>
          ) : (
            <ul className="max-h-40 space-y-1 overflow-y-auto text-[11px]">
              {detailSteps.map((step) => {
                const { text, title } = formatStepSummary(step);
                return (
                  <li
                    key={step.id}
                    className="flex items-center justify-between gap-2 rounded bg-base-100/80 px-2.5 py-1.5"
                  >
                    <span className="truncate text-base-content/90" title={title}>
                      {text}
                    </span>
                    <span className="badge badge-ghost badge-xs shrink-0">
                      {t(`step_status.${step.status}`, { defaultValue: step.status })}
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
