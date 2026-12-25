import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AlertCircle, Compass, Download, Loader2, WifiOff, X } from 'lucide-react';
import { ImportShareCodeModal } from '@/features/modpack-export';
import { useTranslation } from 'react-i18next';
import { useActiveGame } from '@/entities/game';
import { useAutoModUpdateCheck, useModUpdates } from '@/entities/mod';
import { useSettings } from '@/entities/settings';
import { useAppStore } from '@/app/store';
import type { DiscoverModSummaryDto } from '@/shared/api/tauri/bindings';
import { commands } from '@/shared/api/tauri/bindings';
import { adoptOpenedBrowserTab } from '@/entities/browser';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { openSafeExternalUrl } from '@/shared/lib/externalUrl';
import { parseExplicitGameBananaModUrl } from '@/shared/lib/gamebananaUrl';
import type { FeedPill, NsfwMode } from './types';
import {
  parseAuthorSearchPrefix,
  type DiscoverSecondarySort,
  type DiscoverTimeRange,
} from './utils/recentSecondarySort';
import {
  useDiscoverCategories,
  useDiscoverCanonicalCatalog,
  useDiscoverDownloads,
  useDiscoverFeed,
  useDiscoverKnownIds,
  useDiscoverObjects,
  useDiscoverTransferControls,
  usePrefetchDiscoverFeed,
  usePrefetchDiscoverModDetail,
} from './hooks/useDiscoverData';
import { useDiscoverBlacklist } from './hooks/useDiscoverBlacklist';
import { useDiscoverQuickInstall } from './hooks/useDiscoverQuickInstall';
import {
  DEFAULT_DETAIL_PANEL_WIDTH,
  DETAIL_PANEL_WIDTH_STORAGE_KEY,
  GAME_TYPE_TO_GB_ID,
  HIDE_DOWNLOADED_STORAGE_KEY,
  NSFW_MODE_STORAGE_KEY,
  RAIL_COLLAPSED_STORAGE_KEY,
  clampDetailPanelWidth,
  readStoredDetailPanelWidth,
  readStoredHideDownloaded,
  readStoredNsfwMode,
  readStoredRailCollapsed,
  serializeBoolean,
  serializeNsfwMode,
  serializeNumber,
  useStoredState,
} from './hooks/useDiscoverPreferences';
import { useDiscoverInstallStore } from './model/useDiscoverInstallStore';
import {
  computeEffectiveKnownGbIds,
  computeInstalledGbSets,
  computeLatestDownloadedEpochs,
  computeQueuePositionById,
  filterDiscoverFeedItems,
} from './utils/discoverFeedFilters';
import { DiscoverToolbar } from './components/DiscoverToolbar';
import { DiscoverRail } from './components/DiscoverRail';
import { DiscoverDownloadsDrawer } from './components/DiscoverDownloadsDrawer';
import { DiscoverFeedGrid } from './components/DiscoverFeedGrid';
import { DiscoverDetailModal } from './components/DiscoverDetailModal';
import { DiscoverUpdatesView } from './components/DiscoverUpdatesView';
import { formatDiscoverError } from './utils/formatDiscoverError';

function DiscoverPage() {
  const { t } = useTranslation('discover');
  const { activeGame } = useActiveGame();
  const { settings, saveSettingsAsync } = useSettings();

  const gameId = activeGame?.id ?? null;
  const gbGameId =
    activeGame?.game_type !== undefined ? (GAME_TYPE_TO_GB_ID[activeGame.game_type] ?? null) : null;
  const safeModeActive = Boolean(gameId && settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
  const safetyKeywords = useMemo(
    () =>
      (settings?.safety?.keywords ?? [])
        .map((k) => k.trim().toLowerCase())
        .filter((k) => k.length > 0),
    [settings?.safety?.keywords],
  );

  const [selectedCategoryId, setSelectedCategoryId] = useState<number | undefined>(undefined);
  const [selectedAuthor, setSelectedAuthor] = useState<{ id: number; name: string } | null>(null);
  const [activePill, setActivePill] = useState<FeedPill>('all');
  const [sort, setSort] = useState<string>('Generic_Default');
  const [searchInput, setSearchInput] = useState('');
  const [activeSearch, setActiveSearch] = useState('');
  const [nsfwMode, setNsfwMode] = useStoredState<NsfwMode>(
    NSFW_MODE_STORAGE_KEY,
    readStoredNsfwMode,
    serializeNsfwMode,
  );
  const [hideDownloaded, setHideDownloaded] = useStoredState<boolean>(
    HIDE_DOWNLOADED_STORAGE_KEY,
    readStoredHideDownloaded,
    serializeBoolean,
  );
  const [detailPanelWidth, setDetailPanelWidth] = useStoredState<number>(
    DETAIL_PANEL_WIDTH_STORAGE_KEY,
    readStoredDetailPanelWidth,
    serializeNumber,
  );
  const [railCollapsed, setRailCollapsed] = useStoredState<boolean>(
    RAIL_COLLAPSED_STORAGE_KEY,
    readStoredRailCollapsed,
    serializeBoolean,
  );
  const [recentTimeRange, setRecentTimeRange] = useState<DiscoverTimeRange>('all');
  const [recentSecondarySort, setRecentSecondarySort] =
    useState<DiscoverSecondarySort>('latest_updated');
  const {
    blockedAuthorsInput,
    setBlockedAuthorsInput,
    blockedKeywordsInput,
    setBlockedKeywordsInput,
    blockedAuthors,
    blockedKeywords,
    blacklistRuleCount,
    scheduleBlacklistSave,
  } = useDiscoverBlacklist({ settings, saveSettingsAsync });
  const [authorLookupError, setAuthorLookupError] = useState<string | null>(null);
  const [shareImportOpen, setShareImportOpen] = useState(false);
  const [lastShareCode, setLastShareCode] = useState('');
  const [page, setPage] = useState(1);
  const [selectedTarget, setSelectedTarget] = useState<{
    modId: number;
    fileId?: number | null;
    initialSummary?: DiscoverModSummaryDto;
  } | null>(null);
  const [railOpen, setRailOpen] = useState(false);
  const pendingDiscoverMod = useAppStore((state) => state.pendingDiscoverMod ?? null);
  const clearPendingDiscoverMod = useAppStore((state) => state.clearPendingDiscoverMod);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setExplorerSearch = useAppStore((state) => state.setExplorerSearch);
  const [isOnline, setIsOnline] = useState(() =>
    typeof navigator !== 'undefined' ? navigator.onLine : true,
  );
  useAutoModUpdateCheck(gameId, isOnline);
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const authorLookupRequestIdRef = useRef(0);
  const invalidateAuthorLookup = useCallback(() => {
    authorLookupRequestIdRef.current += 1;
  }, []);

  useEffect(() => {
    return () => {
      authorLookupRequestIdRef.current += 1;
    };
  }, []);

  useEffect(() => {
    const href = 'https://images.gamebanana.com';
    if (document.head.querySelector(`link[rel="preconnect"][href="${href}"]`)) return;
    const link = document.createElement('link');
    link.rel = 'preconnect';
    link.href = href;
    link.crossOrigin = 'anonymous';
    document.head.appendChild(link);
  }, []);

  useEffect(() => {
    authorLookupRequestIdRef.current += 1;
    setSelectedCategoryId(undefined);
    setSelectedAuthor(null);
    setAuthorLookupError(null);
    setPage(1);
    setSelectedTarget(null);
  }, [gameId]);

  useEffect(() => {
    if (!pendingDiscoverMod || !gameId) return;
    setSelectedTarget({
      modId: pendingDiscoverMod.modId,
      fileId: pendingDiscoverMod.fileId ?? null,
    });
    clearPendingDiscoverMod?.();
  }, [pendingDiscoverMod, gameId, clearPendingDiscoverMod]);

  useEffect(() => {
    scrollContainerRef.current?.scrollTo?.({ top: 0, behavior: 'auto' });
  }, [page]);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (parseExplicitGameBananaModUrl(trimmed) !== null) {
        return;
      }
      const next = trimmed.length >= 2 ? trimmed : '';
      setActiveSearch((prev) => {
        if (prev !== next) {
          setPage(1);
          return next;
        }
        return prev;
      });
    }, 380);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const effectiveSort = sort;

  const { data: categories = [], isLoading: isLoadingCategories } = useDiscoverCategories(gameId);
  const { data: objects = [], isLoading: isLoadingObjects } = useDiscoverObjects(gameId);
  const { data: catalogEntries = [] } = useDiscoverCanonicalCatalog(gameId);
  const { data: knownGbIds = new Set<number>() } = useDiscoverKnownIds(gameId);
  const { data: downloads = [] } = useDiscoverDownloads(gameId);
  const { pauseDownload, resumeDownload, cancelDownload, retryDownload, clearDownloads } =
    useDiscoverTransferControls(gameId);
  const trackedInstalls = useDiscoverInstallStore((s) => s.tracked);
  const [downloadsDrawerOpen, setDownloadsDrawerOpen] = useState(false);
  const { quickInstallingModId, handleQuickInstall, handleQuickInstallBatch } =
    useDiscoverQuickInstall({
      gameId,
      objects,
      catalogEntries,
      onFallbackToDetail: (mod) => setSelectedTarget({ modId: mod.id, initialSummary: mod }),
    });
  const [clearingFinished, setClearingFinished] = useState(false);
  const [forceModal, setForceModal] = useState(false);
  const [isWideScreen, setIsWideScreen] = useState(() =>
    typeof window !== 'undefined' && typeof window.matchMedia === 'function'
      ? window.matchMedia('(min-width: 1280px)').matches
      : false,
  );
  const downloadsButtonRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia('(min-width: 1280px)');
    const onChange = (event: MediaQueryListEvent) => setIsWideScreen(event.matches);
    setIsWideScreen(mq.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const showDetailAsPanel = Boolean(selectedTarget) && isWideScreen && !forceModal;

  const queuePositionById = useMemo(() => computeQueuePositionById(downloads), [downloads]);

  const activeDownloadsCount = useMemo(
    () =>
      downloads.filter(
        (d) =>
          d.status === 'requested' ||
          d.status === 'in_progress' ||
          trackedInstalls[d.id]?.phase === 'installing',
      ).length,
    [downloads, trackedInstalls],
  );

  const { data: modUpdates = [] } = useModUpdates(gameId);

  const { enabledGbIds, installedGbIds } = useMemo(
    () => computeInstalledGbSets(modUpdates),
    [modUpdates],
  );

  const handleClearFinished = async (ids: string[]) => {
    if (clearingFinished || ids.length === 0) return;
    setClearingFinished(true);
    try {
      const { succeeded, failed } = await clearDownloads.mutateAsync(ids);
      if (failed > 0) {
        toast.error(
          t('queue.clear_partial_toast', {
            succeeded,
            failed,
            defaultValue: `Cleared ${succeeded} download(s); ${failed} failed to remove.`,
          }),
        );
      } else if (succeeded > 0) {
        toast.success(
          t('queue.clear_success_toast', {
            count: succeeded,
            defaultValue: `Cleared ${succeeded} download(s).`,
          }),
        );
      }
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setClearingFinished(false);
    }
  };
  const prefetchModDetail = usePrefetchDiscoverModDetail();
  const prefetchFeed = usePrefetchDiscoverFeed();

  const availableUpdatesCount = useMemo(
    () =>
      modUpdates.filter((item) => item.status === 'available' && !(safeModeActive && !item.is_safe))
        .length,
    [modUpdates, safeModeActive],
  );

  const featuredOnly = activePill === 'featured';

  const {
    data: feed,
    isLoading,
    isFetching,
    error,
    refetch,
  } = useDiscoverFeed({
    gameId,
    page,
    perPage: 18,
    sort: effectiveSort,
    categoryId: selectedCategoryId,
    search: activeSearch,
    authorId: selectedAuthor?.id,
    featuredOnly,
  });

  useEffect(() => {
    const onOnline = () => {
      setIsOnline(true);
      void refetch();
    };
    const onOffline = () => setIsOnline(false);
    window.addEventListener('online', onOnline);
    window.addEventListener('offline', onOffline);
    return () => {
      window.removeEventListener('online', onOnline);
      window.removeEventListener('offline', onOffline);
    };
  }, [refetch]);

  const items = useMemo(() => feed?.items ?? [], [feed?.items]);
  const total = feed?.total ?? 0;
  const isComplete = feed?.is_complete ?? true;

  useEffect(() => {
    if (
      !gameId ||
      activePill === 'updates' ||
      isLoading ||
      isFetching ||
      error ||
      isComplete ||
      items.length === 0
    ) {
      return;
    }
    const timer = window.setTimeout(() => {
      prefetchFeed({
        gameId,
        page: page + 1,
        perPage: 18,
        sort: effectiveSort,
        categoryId: selectedCategoryId,
        search: activeSearch,
        authorId: selectedAuthor?.id,
        featuredOnly,
      });
    }, 600);
    return () => window.clearTimeout(timer);
  }, [
    gameId,
    activePill,
    isLoading,
    isFetching,
    error,
    isComplete,
    items.length,
    page,
    effectiveSort,
    selectedCategoryId,
    activeSearch,
    selectedAuthor?.id,
    featuredOnly,
    prefetchFeed,
  ]);

  const effectiveKnownGbIds = useMemo(
    () => computeEffectiveKnownGbIds(knownGbIds, downloads),
    [knownGbIds, downloads],
  );

  const latestDownloadedEpochByGbId = useMemo(
    () => computeLatestDownloadedEpochs(downloads),
    [downloads],
  );

  const selectedCategory = useMemo(
    () => categories.find((c) => c.id === selectedCategoryId),
    [categories, selectedCategoryId],
  );

  useEffect(() => {
    const summary = selectedTarget?.initialSummary;
    if (!summary || !safeModeActive) return;
    const lowerName = summary.name.toLowerCase();
    const lowerCat = summary.category_name.toLowerCase();
    const keywordBlocked = safetyKeywords.some(
      (kw) => lowerName.includes(kw) || lowerCat.includes(kw),
    );
    if (summary.is_nsfw || keywordBlocked) {
      setSelectedTarget(null);
    }
  }, [selectedTarget, safeModeActive, safetyKeywords]);

  const displayedItems = useMemo(
    () =>
      filterDiscoverFeedItems({
        items,
        safeModeActive,
        safetyKeywords,
        nsfwMode,
        blockedAuthors,
        blockedKeywords,
        selectedCategory,
        activeSearch,
        hideDownloaded,
        effectiveKnownGbIds,
        activePill,
        effectiveSort,
        recentTimeRange,
        recentSecondarySort,
      }),
    [
      items,
      safeModeActive,
      safetyKeywords,
      nsfwMode,
      blockedAuthors,
      blockedKeywords,
      selectedCategory,
      activeSearch,
      hideDownloaded,
      effectiveKnownGbIds,
      activePill,
      effectiveSort,
      recentTimeRange,
      recentSecondarySort,
    ],
  );

  const handleSelectObject = (canonicalName: string) => {
    invalidateAuthorLookup();
    const next = activeSearch.toLowerCase() === canonicalName.toLowerCase() ? '' : canonicalName;
    setSearchInput(next);
    setActiveSearch(next);
    setPage(1);
  };

  const handleResetFilters = () => {
    invalidateAuthorLookup();
    setSelectedCategoryId(undefined);
    setSelectedAuthor(null);
    setAuthorLookupError(null);
    setActivePill('all');
    setSort('Generic_Default');
    setRecentTimeRange('all');
    setRecentSecondarySort('latest_updated');
    setBlockedAuthorsInput('');
    setBlockedKeywordsInput('');
    setSearchInput('');
    setActiveSearch('');
    setHideDownloaded(false);
    setPage(1);
  };

  const handleFilterByAuthor = useCallback(
    (authorId: number, authorName: string) => {
      invalidateAuthorLookup();
      setSelectedAuthor({ id: authorId, name: authorName });
      setSelectedCategoryId(undefined);
      setActiveSearch('');
      setSearchInput('');
      setActivePill('all');
      setPage(1);
    },
    [invalidateAuthorLookup],
  );

  const handleFilterByTag = useCallback(
    (tag: string) => {
      invalidateAuthorLookup();
      setSelectedAuthor(null);
      setSearchInput(tag);
      setActiveSearch(tag);
      setActivePill('all');
      setPage(1);
    },
    [invalidateAuthorLookup],
  );

  if (!gameId) {
    return (
      <div className="flex h-full flex-col items-center justify-center p-8 text-center">
        <Compass className="mb-3 h-10 w-10 text-primary/60" />
        <h2 className="text-base font-semibold text-base-content">{t('no_game_title')}</h2>
        <p className="mt-1 max-w-md text-xs text-base-content/70">{t('no_game_desc')}</p>
      </div>
    );
  }

  const selectedModIdx = selectedTarget
    ? displayedItems.findIndex((item) => item.id === selectedTarget.modId)
    : -1;
  const hasPrevMod = selectedModIdx > 0;
  const hasNextMod = selectedModIdx >= 0 && selectedModIdx < displayedItems.length - 1;

  const sharedDetailModalProps = selectedTarget
    ? {
        gameId,
        modId: selectedTarget.modId,
        highlightFileId: selectedTarget.fileId ?? null,
        initialSummary: selectedTarget.initialSummary,
        objects,
        safeModeActive,
        safetyKeywords,
        isDownloaded: effectiveKnownGbIds.has(selectedTarget.modId),
        installedModName:
          modUpdates.find((u) => u.gb_item_id === selectedTarget.modId)?.mod_name ?? null,
        knownGbIds: effectiveKnownGbIds,
        latestDownloadedEpoch: latestDownloadedEpochByGbId.get(selectedTarget.modId),
        hasUpdate: (() => {
          const dlEpoch = latestDownloadedEpochByGbId.get(selectedTarget.modId);
          const summary = selectedTarget.initialSummary;
          const latestRemoteEpoch = summary ? summary.date_updated || summary.date_modified : 0;
          return dlEpoch !== undefined && latestRemoteEpoch > dlEpoch + 60;
        })(),
        downloads,
        hasPrevMod,
        hasNextMod,
        onSelectPrevMod:
          selectedModIdx >= 0
            ? () => {
                const prev = displayedItems[selectedModIdx - 1];
                if (prev) setSelectedTarget({ modId: prev.id, initialSummary: prev });
              }
            : undefined,
        onSelectNextMod:
          selectedModIdx >= 0
            ? () => {
                const next = displayedItems[selectedModIdx + 1];
                if (next) setSelectedTarget({ modId: next.id, initialSummary: next });
              }
            : undefined,
        onJumpToLibrary: (modName: string) => {
          setExplorerSearch?.(modName);
          setWorkspaceView('mods');
        },
        onClose: () => {
          setForceModal(false);
          setSelectedTarget(null);
        },
      }
    : null;

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <DiscoverToolbar
        trailingActions={
          <button
            ref={downloadsButtonRef}
            type="button"
            onClick={() => setDownloadsDrawerOpen((v) => !v)}
            aria-label={t('queue.title', 'Downloads')}
            title={t('queue.title', 'Downloads')}
            aria-expanded={downloadsDrawerOpen}
            className="btn btn-ghost btn-sm btn-square relative"
          >
            {activeDownloadsCount > 0 ? (
              <Loader2 size={16} className="animate-spin text-primary" />
            ) : (
              <Download size={16} />
            )}
            {activeDownloadsCount > 0 && (
              <span className="badge badge-primary badge-xs absolute -right-1 -top-1 tabular-nums">
                {activeDownloadsCount}
              </span>
            )}
          </button>
        }
        gameId={gameId}
        activePill={activePill}
        onSelectPill={(pill) => {
          authorLookupRequestIdRef.current += 1;
          setActivePill(pill);
          setPage(1);
        }}
        updatesCount={availableUpdatesCount}
        searchInput={searchInput}
        onSearchChange={setSearchInput}
        onSubmitSearch={(overrideValue) => {
          const trimmed = (overrideValue ?? searchInput).trim();
          const requestId = authorLookupRequestIdRef.current + 1;
          authorLookupRequestIdRef.current = requestId;
          setAuthorLookupError(null);
          const authorUsername = parseAuthorSearchPrefix(trimmed);
          if (authorUsername !== null) {
            void commands
              .discoverResolveAuthorId(authorUsername)
              .then((match) => {
                if (authorLookupRequestIdRef.current !== requestId) return;
                if (!match) {
                  setAuthorLookupError(t('author_not_found', { author: authorUsername }));
                  return;
                }
                setSelectedAuthor({ id: match.id, name: match.name });
                setSelectedCategoryId(undefined);
                setSearchInput('');
                setActiveSearch('');
                setActivePill('all');
                setPage(1);
              })
              .catch((err) => {
                if (authorLookupRequestIdRef.current !== requestId) return;
                setAuthorLookupError(formatDiscoverError(err, t));
              });
            return;
          }
          const directModId = parseExplicitGameBananaModUrl(trimmed);
          if (directModId !== null) {
            setSelectedTarget({ modId: directModId });
            setActiveSearch('');
            setPage(1);
            return;
          }
          const next = trimmed.length >= 2 ? trimmed : '';
          setPage(1);
          setActiveSearch(next);
          if (activePill === 'updates') {
            setActivePill('all');
          }
        }}
        onClearSearch={() => {
          authorLookupRequestIdRef.current += 1;
          setSearchInput('');
          setActiveSearch('');
          setAuthorLookupError(null);
          setPage(1);
        }}
        sort={effectiveSort}
        onSortChange={(nextSort) => {
          setSort(nextSort);
          setPage(1);
        }}
        recentTimeRange={recentTimeRange}
        onRecentTimeRangeChange={setRecentTimeRange}
        recentSecondarySort={recentSecondarySort}
        onRecentSecondarySortChange={setRecentSecondarySort}
        blockedAuthorsInput={blockedAuthorsInput}
        onBlockedAuthorsInputChange={(val) => {
          setBlockedAuthorsInput(val);
          scheduleBlacklistSave(val, blockedKeywordsInput);
        }}
        blockedKeywordsInput={blockedKeywordsInput}
        onBlockedKeywordsInputChange={(val) => {
          setBlockedKeywordsInput(val);
          scheduleBlacklistSave(blockedAuthorsInput, val);
        }}
        blacklistRuleCount={blacklistRuleCount}
        nsfwMode={nsfwMode}
        onNsfwModeChange={setNsfwMode}
        safeModeActive={safeModeActive}
        hideDownloaded={hideDownloaded}
        onHideDownloadedChange={setHideDownloaded}
        onResetFilters={handleResetFilters}
        loading={isLoading || isFetching}
        onRefresh={() => void refetch()}
        gbGameId={gbGameId}
        onOpenExternalGb={() => {
          if (gbGameId !== null) {
            void openSafeExternalUrl(`https://gamebanana.com/games/${gbGameId}`);
          }
        }}
        onOpenShareImport={() => setShareImportOpen(true)}
        onSignInGb={() => {
          if (!gameId) return;
          const loginUrl = 'https://gamebanana.com/members/account/login';
          void commands
            .browserOpenAuthTab(loginUrl, null)
            .then(async (label) => {
              const adopted = await adoptOpenedBrowserTab({
                label,
                url: loginUrl,
                title: t('sign_in_gb'),
                expectedGameId: gameId,
              });
              if (!adopted) return;
              useAppStore.getState().openBrowserWithReturn({
                view: 'discover',
                reason: 'gb-auth',
                tabId: label,
              });
            })
            .catch((err) => {
              toast.error(formatAppError(err));
            });
        }}
        railOpen={railOpen || !railCollapsed}
        onToggleRail={() => {
          if (
            typeof window !== 'undefined' &&
            typeof window.matchMedia === 'function' &&
            window.matchMedia('(min-width: 768px)').matches
          ) {
            setRailCollapsed((v) => !v);
          } else {
            setRailOpen((v) => !v);
          }
        }}
      />

      <div className="flex min-h-0 flex-1 overflow-hidden">
        <DiscoverRail
          className={`${railOpen ? 'flex' : 'hidden'} ${railCollapsed ? 'md:hidden' : 'md:flex'}`}
          categories={categories}
          loadingCategories={isLoadingCategories}
          selectedCategoryId={selectedCategoryId}
          onSelectCategory={(id) => {
            authorLookupRequestIdRef.current += 1;
            setSelectedCategoryId(id);
            setSelectedAuthor(null);
            if (activePill === 'updates') {
              setActivePill('all');
            }
            setPage(1);
            setRailOpen(false);
          }}
          totalCount={total}
          objects={objects}
          loadingObjects={isLoadingObjects}
          safeModeActive={safeModeActive}
          activeSearch={activeSearch}
          onSelectObject={(name) => {
            setSelectedAuthor(null);
            if (activePill === 'updates') {
              setActivePill('all');
            }
            handleSelectObject(name);
            setRailOpen(false);
          }}
        />

        <div ref={scrollContainerRef} className="workspace-scroll-owner flex-1 overflow-y-auto p-4">
          <div className="mx-auto max-w-[1600px]">
            {!isOnline && (
              <div className="alert alert-warning mb-4 text-xs">
                <WifiOff className="h-4 w-4 shrink-0" />
                <span>{t('offline_banner')}</span>
              </div>
            )}
            {authorLookupError && (
              <div className="alert alert-warning mb-4 flex items-center justify-between text-xs">
                <span className="flex items-center gap-2">
                  <AlertCircle className="h-4 w-4 shrink-0" />
                  <span>{authorLookupError}</span>
                </span>
                <button
                  type="button"
                  onClick={() => setAuthorLookupError(null)}
                  className="btn btn-ghost btn-xs btn-square"
                  aria-label={t('clear')}
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            )}

            {activePill === 'updates' ? (
              <DiscoverUpdatesView
                key={gameId}
                gameId={gameId}
                safeModeActive={safeModeActive}
                isOffline={!isOnline}
              />
            ) : (
              <DiscoverFeedGrid
                categories={categories}
                selectedCategoryId={selectedCategoryId}
                selectedAuthor={selectedAuthor}
                activeSearch={activeSearch}
                activePill={activePill}
                effectiveSort={effectiveSort}
                recentTimeRange={recentTimeRange}
                recentSecondarySort={recentSecondarySort}
                hideDownloaded={hideDownloaded}
                blacklistRuleCount={blacklistRuleCount}
                nsfwMode={nsfwMode}
                safeModeActive={safeModeActive}
                isLoading={isLoading}
                isFetching={isFetching}
                error={error}
                items={items}
                displayedItems={displayedItems}
                total={total}
                page={page}
                isComplete={isComplete}
                downloads={downloads}
                trackedInstalls={trackedInstalls}
                queuePositionById={queuePositionById}
                quickInstallingModId={quickInstallingModId}
                detailOpen={showDetailAsPanel}
                selectedModId={selectedTarget?.modId ?? null}
                effectiveKnownGbIds={effectiveKnownGbIds}
                enabledGbIds={enabledGbIds}
                installedGbIds={installedGbIds}
                latestDownloadedEpochByGbId={latestDownloadedEpochByGbId}
                onClearAuthor={() => {
                  invalidateAuthorLookup();
                  setSelectedAuthor(null);
                  setPage(1);
                }}
                onClearSearch={() => {
                  invalidateAuthorLookup();
                  setSearchInput('');
                  setActiveSearch('');
                  setPage(1);
                }}
                onClearHideDownloaded={() => setHideDownloaded(false)}
                onClearNsfwHide={() => setNsfwMode('blur')}
                onClearRecentTimeRange={() => setRecentTimeRange('all')}
                onClearBlacklist={() => {
                  setBlockedAuthorsInput('');
                  setBlockedKeywordsInput('');
                  scheduleBlacklistSave('', '');
                }}
                onRetry={() => void refetch()}
                onPageChange={setPage}
                onResetFilters={handleResetFilters}
                onQuickInstall={(mod) => void handleQuickInstall(mod)}
                onCancelDownload={(id) => cancelDownload.mutate(id)}
                onRetryDownload={(id) => retryDownload.mutate(id)}
                onSelectMod={(mod) => {
                  setForceModal(false);
                  setSelectedTarget({ modId: mod.id, initialSummary: mod });
                }}
                onPrefetchMod={prefetchModDetail}
              />
            )}
          </div>
        </div>

        {showDetailAsPanel && sharedDetailModalProps && (
          <DiscoverDetailModal
            {...sharedDetailModalProps}
            onFilterByAuthor={handleFilterByAuthor}
            onFilterByTag={handleFilterByTag}
            variant="panel"
            panelWidth={detailPanelWidth}
            onResizePanel={(nextWidth) =>
              setDetailPanelWidth(clampDetailPanelWidth(nextWidth, window.innerWidth))
            }
            onResetPanelWidth={() => setDetailPanelWidth(DEFAULT_DETAIL_PANEL_WIDTH)}
            onExpandModal={() => setForceModal(true)}
          />
        )}
      </div>

      {!showDetailAsPanel && sharedDetailModalProps && (
        <DiscoverDetailModal
          {...sharedDetailModalProps}
          onFilterByAuthor={handleFilterByAuthor}
          onFilterByTag={handleFilterByTag}
        />
      )}

      <DiscoverDownloadsDrawer
        open={downloadsDrawerOpen}
        downloads={downloads}
        trackedInstalls={trackedInstalls}
        queuePositionById={queuePositionById}
        pausePending={pauseDownload.isPending}
        resumePending={resumeDownload.isPending}
        cancelPending={cancelDownload.isPending}
        retryPending={retryDownload.isPending}
        clearPending={clearingFinished}
        returnFocusRef={downloadsButtonRef}
        onPause={(id) => pauseDownload.mutate(id)}
        onResume={(id) => resumeDownload.mutate(id)}
        onCancel={(id) => cancelDownload.mutate(id)}
        onRetry={(id) => retryDownload.mutate(id)}
        onClearFinished={(ids) => void handleClearFinished(ids)}
        onSelectModId={(modId) => setSelectedTarget({ modId })}
        onOpenFullDownloads={() => setWorkspaceView('downloads')}
        onOpenModInbox={() => setWorkspaceView('mod-inbox')}
        onClose={() => setDownloadsDrawerOpen(false)}
      />

      <ImportShareCodeModal
        open={shareImportOpen}
        activeGameId={gameId}
        activeGameType={activeGame?.game_type != null ? String(activeGame.game_type) : null}
        knownGbIds={effectiveKnownGbIds}
        initialCode={lastShareCode}
        onCodeChange={setLastShareCode}
        onInstallMissing={(ids) => void handleQuickInstallBatch(ids)}
        onClose={() => setShareImportOpen(false)}
        onOpenModId={(modId) => setSelectedTarget({ modId })}
      />
    </div>
  );
}

export default DiscoverPage;
