import { Search } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { FILTERS, type ConfidenceFilter, type SortMode } from '../importBatchWizardModel';

interface ImportBatchWizardToolbarProps {
  search: string;
  onSearchChange: (value: string) => void;
  sort: SortMode;
  onSortChange: (value: SortMode) => void;
  filter: ConfidenceFilter;
  onFilterChange: (value: ConfidenceFilter) => void;
  filterCounts: Record<ConfidenceFilter, number>;
  failedCount: number;
  selectedCount: number;
  actionsDisabled: boolean;
  onSkipFailed: () => void;
  onBulkProceed: () => void;
  onBulkSkip: () => void;
}

export function ImportBatchWizardToolbar({
  search,
  onSearchChange,
  sort,
  onSortChange,
  filter,
  onFilterChange,
  filterCounts,
  failedCount,
  selectedCount,
  actionsDisabled,
  onSkipFailed,
  onBulkProceed,
  onBulkSkip,
}: ImportBatchWizardToolbarProps) {
  const { t } = useTranslation(['match_wizard']);

  const visibleFilters = FILTERS.filter(
    (candidate) => candidate === 'all' || filter === candidate || filterCounts[candidate] > 0,
  );

  return (
    <div className="border-b border-base-300 px-5 py-3">
      <div className="flex flex-wrap items-center gap-2">
        <label className="input input-bordered input-sm flex min-w-56 flex-1 items-center gap-2">
          <Search size={14} className="shrink-0 text-base-content/45" aria-hidden="true" />
          <input
            className="min-w-0 grow bg-transparent"
            value={search}
            onChange={(event) => onSearchChange(event.target.value)}
            placeholder={t('search_placeholder')}
          />
        </label>
        <select
          className="select select-bordered select-sm"
          value={sort}
          onChange={(event) => onSortChange(event.target.value as SortMode)}
          aria-label={t('sort.label')}
        >
          <option value="review">{t('sort.review')}</option>
          <option value="confidence_desc">{t('sort.confidence_desc')}</option>
          <option value="name">{t('sort.name')}</option>
        </select>
      </div>

      <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
        {visibleFilters.map((candidate) => (
          <button
            key={candidate}
            type="button"
            className={`btn btn-xs ${filter === candidate ? 'btn-primary' : 'btn-ghost'}`}
            onClick={() => onFilterChange(candidate)}
          >
            {t(`filters.${candidate}`)}{' '}
            <span className="opacity-65">{filterCounts[candidate]}</span>
          </button>
        ))}
        <div className="ml-auto flex flex-wrap items-center justify-end gap-2">
          {failedCount > 0 && (
            <button
              type="button"
              className="btn btn-warning btn-xs"
              disabled={actionsDisabled}
              onClick={onSkipFailed}
            >
              {t('actions.skip_failed', { count: failedCount })}
            </button>
          )}
          {selectedCount > 0 && (
            <div className="flex items-center gap-1.5">
              <span className="text-xs text-base-content/65">
                {t('selection.count', { count: selectedCount })}
              </span>
              <button
                type="button"
                className="btn btn-success btn-xs"
                disabled={actionsDisabled}
                onClick={onBulkProceed}
              >
                {t('actions.set_proceed')}
              </button>
              <button
                type="button"
                className="btn btn-warning btn-xs"
                disabled={actionsDisabled}
                onClick={onBulkSkip}
              >
                {t('actions.set_skip')}
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
