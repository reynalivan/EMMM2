import type { ReactNode } from 'react';
import { useEffect, useRef, useState } from 'react';
import {
  ArrowUpCircle,
  ExternalLink,
  PackagePlus,
  PanelLeft,
  RefreshCw,
  Search,
  SlidersHorizontal,
  X,
} from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { useTranslation } from 'react-i18next';
import { usePrefersReducedMotion } from '@/shared/lib/hooks/usePrefersReducedMotion';
import { LiquidSurface } from '@/shared/ui/liquid';
import { useDiscoverSearchSuggestions } from '../hooks/useDiscoverData';
import { parseExplicitGameBananaModUrl } from '@/shared/lib/gamebananaUrl';
import { SORT_OPTIONS, type FeedPill, type NsfwMode } from '../types';
import type { DiscoverSecondarySort, DiscoverTimeRange } from '../utils/recentSecondarySort';

interface DiscoverToolbarProps {
  gameId: string | null;
  activePill: FeedPill;
  onSelectPill: (pill: FeedPill) => void;
  updatesCount?: number;
  searchInput: string;
  onSearchChange: (value: string) => void;
  onSubmitSearch: (overrideValue?: string) => void;
  onClearSearch: () => void;
  sort: string;
  onSortChange: (sort: string) => void;
  recentTimeRange?: DiscoverTimeRange;
  onRecentTimeRangeChange?: (range: DiscoverTimeRange) => void;
  recentSecondarySort?: DiscoverSecondarySort;
  onRecentSecondarySortChange?: (sort: DiscoverSecondarySort) => void;
  blockedAuthorsInput?: string;
  onBlockedAuthorsInputChange?: (value: string) => void;
  blockedKeywordsInput?: string;
  onBlockedKeywordsInputChange?: (value: string) => void;
  blacklistRuleCount?: number;
  nsfwMode: NsfwMode;
  onNsfwModeChange: (mode: NsfwMode) => void;
  safeModeActive: boolean;
  hideDownloaded: boolean;
  onHideDownloadedChange: (hide: boolean) => void;
  onResetFilters: () => void;
  loading: boolean;
  onRefresh: () => void;
  gbGameId: number | null;
  onOpenExternalGb: () => void;
  onOpenShareImport?: () => void;
  onSignInGb?: () => void;
  railOpen?: boolean;
  onToggleRail?: () => void;
  trailingActions?: ReactNode;
}

const FEED_PILLS: Array<{ id: FeedPill; labelKey: string }> = [
  { id: 'all', labelKey: 'pills.all' },
  { id: 'featured', labelKey: 'pills.featured' },
  { id: 'downloaded', labelKey: 'pills.downloaded' },
  { id: 'updates', labelKey: 'pills.updates' },
];

export function DiscoverToolbar({
  gameId,
  activePill,
  onSelectPill,
  updatesCount = 0,
  searchInput,
  onSearchChange,
  onSubmitSearch,
  onClearSearch,
  sort,
  onSortChange,
  recentTimeRange = 'all',
  onRecentTimeRangeChange,
  recentSecondarySort = 'latest_updated',
  onRecentSecondarySortChange,
  blockedAuthorsInput = '',
  onBlockedAuthorsInputChange,
  blockedKeywordsInput = '',
  onBlockedKeywordsInputChange,
  blacklistRuleCount = 0,
  nsfwMode,
  onNsfwModeChange,
  safeModeActive,
  hideDownloaded,
  onHideDownloadedChange,
  onResetFilters,
  loading,
  onRefresh,
  gbGameId,
  onOpenExternalGb,
  onOpenShareImport,
  onSignInGb,
  railOpen = false,
  onToggleRail,
  trailingActions,
}: DiscoverToolbarProps) {
  const { t } = useTranslation('discover');
  const prefersReducedMotion = usePrefersReducedMotion();
  const [filterOpen, setFilterOpen] = useState(false);
  const [suggestionsOpen, setSuggestionsOpen] = useState(false);
  const [activeSuggestionIdx, setActiveSuggestionIdx] = useState(-1);
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const searchInputRef = useRef<HTMLInputElement>(null);
  const searchContainerRef = useRef<HTMLFormElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const trimmed = searchInput.trim();
    if (trimmed.length < 2 || parseExplicitGameBananaModUrl(trimmed) !== null) {
      setDebouncedQuery('');
      return;
    }
    const timer = window.setTimeout(() => setDebouncedQuery(trimmed), 350);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const { data: suggestions = [] } = useDiscoverSearchSuggestions(gameId, debouncedQuery);

  useEffect(() => {
    setActiveSuggestionIdx(-1);
  }, [suggestions]);

  useEffect(() => {
    const onDocClick = (e: MouseEvent) => {
      if (popoverRef.current && !popoverRef.current.contains(e.target as Node)) {
        setFilterOpen(false);
      }
      if (searchContainerRef.current && !searchContainerRef.current.contains(e.target as Node)) {
        setSuggestionsOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setFilterOpen(false);
        setSuggestionsOpen(false);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    document.addEventListener('mousedown', onDocClick);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, []);

  const activeBadgeCount =
    (hideDownloaded ? 1 : 0) +
    (recentTimeRange !== 'all' ? 1 : 0) +
    (recentSecondarySort !== 'latest_updated' ? 1 : 0) +
    (blacklistRuleCount > 0 ? 1 : 0) +
    (!safeModeActive && nsfwMode === 'hide' ? 1 : 0);

  return (
    <div className="relative z-20 flex h-12 shrink-0 items-center justify-between gap-3 border-b border-base-content/10 bg-base-200 px-3">
      <div className="flex h-full min-w-0 items-center gap-2">
        {onToggleRail && (
          <button
            type="button"
            onClick={onToggleRail}
            aria-label={t('toggle_filters')}
            title={t('toggle_filters')}
            aria-expanded={railOpen}
            className="btn btn-ghost btn-sm btn-square shrink-0 text-base-content/75 hover:text-base-content"
          >
            <PanelLeft className="h-4 w-4" aria-hidden="true" />
          </button>
        )}
        <div
          role="group"
          aria-label={t('feed_pills_label')}
          className="flex h-full items-stretch gap-1 overflow-x-auto"
        >
          {FEED_PILLS.map((pill) => {
            const active = activePill === pill.id;
            return (
              <button
                key={pill.id}
                type="button"
                aria-pressed={active}
                onClick={() => onSelectPill(pill.id)}
                className={`relative flex shrink-0 items-center gap-1.5 border-b-2 px-2.5 text-xs font-medium transition-colors duration-150 ${
                  active
                    ? 'border-primary text-base-content'
                    : 'border-transparent text-base-content/70 hover:text-base-content'
                }`}
              >
                {pill.id === 'updates' && (
                  <ArrowUpCircle className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>{t(pill.labelKey)}</span>
                {pill.id === 'updates' && updatesCount > 0 && (
                  <span
                    className={`badge badge-xs font-mono tabular-nums ${
                      active ? 'badge-primary' : 'badge-warning'
                    }`}
                  >
                    {updatesCount}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        <form
          ref={searchContainerRef}
          onSubmit={(e) => {
            e.preventDefault();
            if (suggestionsOpen && activeSuggestionIdx >= 0 && suggestions[activeSuggestionIdx]) {
              const picked = suggestions[activeSuggestionIdx];
              onSearchChange(picked);
              onSubmitSearch(picked);
            } else {
              onSubmitSearch();
            }
            setSuggestionsOpen(false);
          }}
          className="relative w-44 lg:w-64"
        >
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-base-content/65"
            aria-hidden="true"
          />
          <input
            ref={searchInputRef}
            type="search"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={suggestionsOpen && suggestions.length > 0}
            aria-controls="discover-search-suggestions"
            aria-label={t('search_placeholder')}
            value={searchInput}
            onFocus={() => setSuggestionsOpen(true)}
            onChange={(e) => {
              onSearchChange(e.target.value);
              setSuggestionsOpen(true);
            }}
            onPaste={(e) => {
              const pasted = e.clipboardData?.getData('text') ?? '';
              if (parseExplicitGameBananaModUrl(pasted) !== null) {
                e.preventDefault();
                onSearchChange(pasted.trim());
                onSubmitSearch(pasted.trim());
                setSuggestionsOpen(false);
              }
            }}
            onKeyDown={(e) => {
              if (!suggestionsOpen || suggestions.length === 0) return;
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setActiveSuggestionIdx((idx) => (idx + 1) % suggestions.length);
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setActiveSuggestionIdx((idx) => (idx <= 0 ? suggestions.length - 1 : idx - 1));
              } else if (e.key === 'Escape') {
                setSuggestionsOpen(false);
              }
            }}
            placeholder={t('search_placeholder')}
            className="input input-bordered input-sm w-full pl-8 pr-7 text-xs"
          />
          {searchInput && (
            <button
              type="button"
              onClick={() => {
                onClearSearch();
                setSuggestionsOpen(false);
              }}
              aria-label={t('clear')}
              className="absolute right-2 top-1/2 -translate-y-1/2 text-base-content/65 hover:text-base-content"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
          {suggestionsOpen && suggestions.length > 0 && searchInput.trim().length >= 2 && (
            <ul
              id="discover-search-suggestions"
              role="listbox"
              aria-label={t('suggestions_label')}
              className="absolute left-0 right-0 top-full z-50 mt-1.5 max-h-64 overflow-y-auto rounded-box border border-base-content/15 bg-base-200 p-1 shadow-lg"
            >
              {suggestions.slice(0, 8).map((suggestion, idx) => {
                const isSelected = idx === activeSuggestionIdx;
                return (
                  <li key={suggestion} role="option" aria-selected={isSelected}>
                    <button
                      type="button"
                      onMouseDown={(e) => {
                        e.preventDefault();
                        onSearchChange(suggestion);
                        onSubmitSearch(suggestion);
                        setSuggestionsOpen(false);
                      }}
                      className={`flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-xs transition-colors ${
                        isSelected
                          ? 'bg-primary/15 text-primary'
                          : 'text-base-content/85 hover:bg-base-300/60'
                      }`}
                    >
                      <Search
                        className="h-3 w-3 shrink-0 text-base-content/50"
                        aria-hidden="true"
                      />
                      <span className="truncate">{suggestion}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </form>

        <select
          aria-label={t('sort_order')}
          title={t('sort_order')}
          value={sort}
          onChange={(e) => onSortChange(e.target.value)}
          className="select select-bordered select-sm hidden w-36 shrink-0 text-xs sm:inline-flex lg:w-40"
        >
          {SORT_OPTIONS.map((opt) => (
            <option key={opt.value} value={opt.value}>
              {t(opt.labelKey)}
            </option>
          ))}
        </select>

        <div className="relative" ref={popoverRef}>
          <button
            type="button"
            aria-expanded={filterOpen}
            aria-haspopup="dialog"
            onClick={() => setFilterOpen((v) => !v)}
            className={`btn btn-sm gap-1.5 transition-[background-color,border-color,color,transform] duration-150 active:scale-[0.98] motion-reduce:transform-none motion-reduce:transition-none ${
              activeBadgeCount > 0 ? 'btn-primary btn-outline' : 'btn-ghost border-base-content/10'
            }`}
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
            <span className="text-xs">{t('options')}</span>
            {activeBadgeCount > 0 && (
              <span className="badge badge-primary badge-xs font-mono tabular-nums">
                {activeBadgeCount}
              </span>
            )}
          </button>

          <AnimatePresence>
            {filterOpen && (
              <motion.div
                role="dialog"
                aria-label={t('feed_prefs')}
                initial={prefersReducedMotion ? { opacity: 0 } : { opacity: 0, scale: 0.96 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={prefersReducedMotion ? { opacity: 0 } : { opacity: 0, scale: 0.96 }}
                transition={{ duration: 0.15, ease: [0.23, 1, 0.32, 1] }}
                className="absolute right-0 top-full z-40 mt-2 origin-top-right"
              >
                <LiquidSurface
                  liquidRole="overlay"
                  className="w-72 rounded-box border border-base-content/10 bg-base-200/95"
                  contentClassName="space-y-3 p-4"
                >
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-semibold text-base-content">
                      {t('feed_prefs')}
                    </span>
                    {activeBadgeCount > 0 && (
                      <button
                        type="button"
                        onClick={onResetFilters}
                        className="link link-primary text-[11px]"
                      >
                        {t('reset_all')}
                      </button>
                    )}
                  </div>

                  <label className="block sm:hidden">
                    <span className="text-[11px] text-base-content/75">{t('sort_order')}</span>
                    <select
                      value={sort}
                      onChange={(e) => onSortChange(e.target.value)}
                      className="select select-bordered select-sm mt-1 w-full text-xs"
                    >
                      {SORT_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {t(opt.labelKey)}
                        </option>
                      ))}
                    </select>
                  </label>

                  <div>
                    <div className="mb-1 text-[11px] font-medium text-base-content/70">
                      {t('toolbar_groups.filters', 'Filters')}
                    </div>
                    <span className="text-[11px] text-base-content/75">{t('nsfw_label')}</span>
                    {safeModeActive ? (
                      <div className="mt-1 rounded-lg border border-success/30 bg-success/10 px-2.5 py-1.5 text-[11px] text-success">
                        {t('nsfw.safe_mode_locked')}
                      </div>
                    ) : (
                      <div className="mt-1 grid grid-cols-3 gap-1 rounded-lg border border-base-content/10 bg-base-100 p-0.5">
                        {(['blur', 'hide', 'show'] as const).map((mode) => (
                          <button
                            key={mode}
                            type="button"
                            aria-pressed={nsfwMode === mode}
                            onClick={() => onNsfwModeChange(mode)}
                            className={`rounded-md py-1 text-[11px] font-medium transition-[background-color,color] duration-150 ${
                              nsfwMode === mode
                                ? 'bg-primary/20 text-primary'
                                : 'text-base-content/75 hover:text-base-content'
                            }`}
                          >
                            {t(`nsfw.${mode}`)}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>

                  <label className="flex cursor-pointer items-center justify-between border-t border-base-content/10 pt-2 text-xs text-base-content">
                    <span>{t('hide_downloaded')}</span>
                    <input
                      type="checkbox"
                      checked={hideDownloaded}
                      onChange={(e) => onHideDownloadedChange(e.target.checked)}
                      className="checkbox checkbox-primary checkbox-xs"
                    />
                  </label>

                  {(sort === 'Generic_LatestUpdated' || sort === 'Generic_Newest') &&
                    onRecentTimeRangeChange &&
                    onRecentSecondarySortChange && (
                      <div className="space-y-2 border-t border-base-content/10 pt-2">
                        <label className="block">
                          <span className="text-[11px] text-base-content/75">
                            {t('recent_window.label')}
                          </span>
                          <select
                            value={recentTimeRange}
                            onChange={(e) =>
                              onRecentTimeRangeChange(e.target.value as DiscoverTimeRange)
                            }
                            className="select select-bordered select-xs mt-1 w-full text-xs"
                          >
                            <option value="all">{t('recent_window.all')}</option>
                            <option value="30d">{t('recent_window.30d')}</option>
                            <option value="90d">{t('recent_window.90d')}</option>
                            <option value="180d">{t('recent_window.180d')}</option>
                          </select>
                        </label>
                        <label className="block">
                          <span className="text-[11px] text-base-content/75">
                            {t('secondary_sort.label')}
                          </span>
                          <select
                            value={recentSecondarySort}
                            onChange={(e) =>
                              onRecentSecondarySortChange(e.target.value as DiscoverSecondarySort)
                            }
                            className="select select-bordered select-xs mt-1 w-full text-xs"
                          >
                            <option value="latest_updated">
                              {t('secondary_sort.latest_updated')}
                            </option>
                            <option value="most_liked">{t('secondary_sort.most_liked')}</option>
                            <option value="most_downloaded">
                              {t('secondary_sort.most_downloaded')}
                            </option>
                            <option value="most_commented">
                              {t('secondary_sort.most_commented')}
                            </option>
                          </select>
                        </label>
                      </div>
                    )}

                  {onBlockedAuthorsInputChange && onBlockedKeywordsInputChange && (
                    <div className="space-y-2 border-t border-base-content/10 pt-2">
                      <div className="text-[11px] font-medium text-base-content/70">
                        {t('toolbar_groups.blacklist', 'Blacklist')}
                      </div>
                      <label className="block">
                        <span className="text-[11px] text-base-content/75">
                          {t('blacklist.authors_label')}
                        </span>
                        <input
                          type="text"
                          value={blockedAuthorsInput}
                          onChange={(e) => onBlockedAuthorsInputChange(e.target.value)}
                          placeholder={t('blacklist.authors_placeholder')}
                          className="input input-bordered input-xs mt-1 w-full text-xs"
                        />
                      </label>
                      <label className="block">
                        <span className="text-[11px] text-base-content/75">
                          {t('blacklist.keywords_label')}
                        </span>
                        <input
                          type="text"
                          value={blockedKeywordsInput}
                          onChange={(e) => onBlockedKeywordsInputChange(e.target.value)}
                          placeholder={t('blacklist.keywords_placeholder')}
                          className="input input-bordered input-xs mt-1 w-full text-xs"
                        />
                      </label>
                    </div>
                  )}

                  {onOpenShareImport && (
                    <div className="space-y-1 border-t border-base-content/10 pt-2">
                      <div className="text-[11px] font-medium text-base-content/70">
                        {t('toolbar_groups.modpacks', 'Modpacks')}
                      </div>
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs w-full justify-start gap-1.5 text-xs"
                        onClick={() => {
                          setFilterOpen(false);
                          onOpenShareImport();
                        }}
                      >
                        <PackagePlus
                          className="h-3.5 w-3.5 text-base-content/70"
                          aria-hidden="true"
                        />
                        <span>{t('import_share_code', 'Share code')}</span>
                      </button>
                    </div>
                  )}

                  {onSignInGb && (
                    <div className="space-y-1 border-t border-base-content/10 pt-2">
                      <div className="text-[11px] font-medium text-base-content/70">
                        {t('toolbar_groups.account', 'Account')}
                      </div>
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs w-full justify-start text-xs"
                        onClick={() => {
                          setFilterOpen(false);
                          onSignInGb();
                        }}
                      >
                        {t('sign_in_gb')}
                      </button>
                    </div>
                  )}
                </LiquidSurface>
              </motion.div>
            )}
          </AnimatePresence>
        </div>

        <button
          type="button"
          disabled={loading}
          onClick={onRefresh}
          aria-label={t('refresh')}
          className="btn btn-ghost btn-sm btn-square transition-[background-color,color,transform] duration-150 active:scale-[0.98] disabled:opacity-60 motion-reduce:transform-none motion-reduce:transition-none"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin text-primary' : ''}`} />
        </button>

        {gbGameId !== null && (
          <button
            type="button"
            onClick={onOpenExternalGb}
            title={t('open_gb')}
            aria-label={t('open_gb')}
            className="btn btn-ghost btn-sm btn-square hidden transition-[background-color,color,transform] duration-150 active:scale-[0.98] motion-reduce:transform-none motion-reduce:transition-none md:inline-flex"
          >
            <ExternalLink className="h-3.5 w-3.5 text-base-content/75" aria-hidden="true" />
          </button>
        )}

        {trailingActions}
      </div>
    </div>
  );
}
