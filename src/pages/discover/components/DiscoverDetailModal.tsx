import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import { AlertCircle, ShieldAlert } from 'lucide-react';
import { motion } from 'motion/react';
import { useTranslation } from 'react-i18next';
import type {
  BrowserDownloadDto,
  DiscoverFileEntryDto,
  DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';
import type { ObjectSummary } from '@/entities/game-object';
import { commands } from '@/shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { usePrefersReducedMotion } from '@/shared/lib/hooks/usePrefersReducedMotion';
import { formatAppError } from '@/shared/lib/appError';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import { toast } from '@/shared/ui/toast';
import { adoptOpenedBrowserTab } from '@/entities/browser';
import {
  useDiscoverCanonicalCatalog,
  useDiscoverDownloadMutation,
  useDiscoverFileContents,
  useDiscoverModDetail,
  useDiscoverTransferControls,
} from '../hooks/useDiscoverData';
import { DetailDownloadsSection } from './detail/DetailDownloadsSection';
import { selectMatchingDownload } from '../utils/selectMatchingDownload';
import { DetailHeader } from './detail/DetailHeader';
import { DetailImageGallery } from './detail/DetailImageGallery';
import { DetailMetadataAccordions } from './detail/DetailMetadataAccordions';
import { DetailRequirementsSection } from './detail/DetailRequirementsSection';
import { LocalModLinkPicker } from './detail/LocalModLinkPicker';
import { useLocalModLinkPicker } from './detail/useLocalModLinkPicker';
import { DiscoverExclusiveConfirmModal } from './DiscoverExclusiveConfirmModal';
import {
  useDiscoverInstallStore,
  type DiscoverInstallAction,
} from '../model/useDiscoverInstallStore';
import { buildDiscoverDownloadRequest } from '../utils/buildDiscoverDownloadRequest';
import { resolveTargetRecommendation } from '../utils/recommendTargetObject';
import { fetchEnabledModsUnderObject } from '../utils/enabledModsPreview';

interface DiscoverDetailModalProps {
  gameId: string;
  modId: number;
  highlightFileId?: number | null;
  initialSummary?: DiscoverModSummaryDto;
  objects: ObjectSummary[];
  safeModeActive?: boolean;
  safetyKeywords?: string[];
  isDownloaded: boolean;
  installedModName?: string | null;
  knownGbIds?: ReadonlySet<number>;
  hasUpdate?: boolean;
  latestDownloadedEpoch?: number;
  downloads: BrowserDownloadDto[];
  variant?: 'modal' | 'panel';
  panelWidth?: number;
  onResizePanel?: (width: number) => void;
  onResetPanelWidth?: () => void;
  onExpandModal?: () => void;
  onSelectPrevMod?: () => void;
  onSelectNextMod?: () => void;
  hasPrevMod?: boolean;
  hasNextMod?: boolean;
  onFilterByAuthor?: (authorId: number, authorName: string) => void;
  onFilterByTag?: (tag: string) => void;
  onJumpToLibrary?: (modName: string) => void;
  onClose: () => void;
}

function isBlockedDownloadError(message: string): boolean {
  return /401|403|429|access_denied|rate_limited|html_challenge|forbidden/i.test(message);
}

export function DiscoverDetailModal({
  gameId,
  modId,
  highlightFileId = null,
  initialSummary,
  objects,
  safeModeActive = false,
  safetyKeywords = [],
  isDownloaded,
  installedModName,
  knownGbIds,
  hasUpdate = false,
  latestDownloadedEpoch,
  downloads,
  variant = 'modal',
  panelWidth = 600,
  onResizePanel,
  onResetPanelWidth,
  onExpandModal,
  onSelectPrevMod,
  onSelectNextMod,
  hasPrevMod = false,
  hasNextMod = false,
  onFilterByAuthor,
  onFilterByTag,
  onJumpToLibrary,
  onClose,
}: DiscoverDetailModalProps) {
  const { t } = useTranslation('discover');
  const prefersReducedMotion = usePrefersReducedMotion();
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const bodyScrollRef = useRef<HTMLDivElement>(null);

  const { data: detail, isLoading, error } = useDiscoverModDetail(modId);
  const { data: catalogEntries = [] } = useDiscoverCanonicalCatalog(gameId);
  const downloadMutation = useDiscoverDownloadMutation(gameId);
  const { pauseDownload, resumeDownload, cancelDownload } = useDiscoverTransferControls(gameId);
  const trackedInstalls = useDiscoverInstallStore((s) => s.tracked);
  const trackDownload = useDiscoverInstallStore((s) => s.trackDownload);

  const [activeImageIdx, setActiveImageIdx] = useState(0);
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [failedImages, setFailedImages] = useState<Record<string, boolean>>({});
  const [avatarError, setAvatarError] = useState(false);
  const [selectedObjectId, setSelectedObjectId] = useState<string>('');
  const [objectOverrideManual, setObjectOverrideManual] = useState(false);
  const [installingFileId, setInstallingFileId] = useState<number | null>(null);
  const [pendingExeFile, setPendingExeFile] = useState<DiscoverFileEntryDto | null>(null);
  const [pendingExclusivePreFlight, setPendingExclusivePreFlight] = useState<{
    modId: number;
    modName: string;
    file: DiscoverFileEntryDto;
    objectName: string;
    enabledModNames: string[];
  } | null>(null);
  const preFlightRequestIdRef = useRef(0);
  const [blockedError, setBlockedError] = useState<string | null>(null);
  const [archiveHintReady, setArchiveHintReady] = useState(false);
  const [isResizingPanel, setIsResizingPanel] = useState(false);

  const handlePanelResizeStart = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!onResizePanel) return;
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = panelWidth;
    setIsResizingPanel(true);

    const onPointerMove = (moveEvent: PointerEvent) => {
      const next = startWidth + (startX - moveEvent.clientX);
      onResizePanel(next);
    };
    const onPointerUp = () => {
      setIsResizingPanel(false);
      window.removeEventListener('pointermove', onPointerMove);
      window.removeEventListener('pointerup', onPointerUp);
    };
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', onPointerUp);
  };

  const linkPicker = useLocalModLinkPicker({
    gameId,
    modId,
    highlightFileId,
    firstFileId: detail?.files?.[0]?.id ?? null,
    safeModeActive,
  });

  useEffect(() => {
    preFlightRequestIdRef.current += 1;
    setActiveImageIdx(0);
    setFailedImages({});
    setAvatarError(false);
    setBlockedError(null);
    setSelectedObjectId('');
    setObjectOverrideManual(false);
    setInstallingFileId(null);
    setPendingExeFile(null);
    setPendingExclusivePreFlight(null);
    setArchiveHintReady(false);
    if (bodyScrollRef.current) {
      if (typeof bodyScrollRef.current.scrollTo === 'function') {
        bodyScrollRef.current.scrollTo({ top: 0, behavior: 'auto' });
      } else {
        bodyScrollRef.current.scrollTop = 0;
      }
    }
    const timer = window.setTimeout(() => setArchiveHintReady(true), 300);
    return () => {
      preFlightRequestIdRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [modId]);

  useEffect(() => {
    const previousFocus =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const frame = window.requestAnimationFrame(() => closeButtonRef.current?.focus());
    return () => {
      window.cancelAnimationFrame(frame);
      if (previousFocus?.isConnected) previousFocus.focus();
    };
  }, []);

  const activeData = detail ?? initialSummary;

  const baseMatchInput = useMemo(
    () =>
      activeData
        ? {
            name: activeData.name,
            category_name: activeData.category_name,
            subcategory_name: activeData.subcategory_name,
            mapped_category: activeData.mapped_category,
            tags: detail?.tags,
            file_names: detail?.files?.map((f) => f.file_name),
            description_html: detail?.description_html,
            description_lines: detail?.description_lines,
          }
        : null,
    [activeData, detail],
  );

  const quickRecommendation = useMemo(
    () => resolveTargetRecommendation(baseMatchInput, objects, catalogEntries),
    [baseMatchInput, objects, catalogEntries],
  );

  // Lazy-fetch archive tree for 1 primary file only when text signals aren't already confident.
  const primaryArchiveFileId = useMemo(() => {
    const files = detail?.files ?? [];
    if (highlightFileId) {
      const match = files.find((f) => f.id === highlightFileId && f.has_contents);
      if (match) return match.id;
    }
    return files.find((f) => f.has_contents)?.id ?? null;
  }, [detail?.files, highlightFileId]);

  const needArchiveHint = Boolean(
    archiveHintReady &&
    (typeof navigator === 'undefined' || navigator.onLine) &&
    primaryArchiveFileId &&
    (!quickRecommendation ||
      quickRecommendation.kind !== 'object' ||
      quickRecommendation.score < 85),
  );
  const { data: primaryArchiveEntries = [] } = useDiscoverFileContents(
    primaryArchiveFileId,
    needArchiveHint,
  );

  const recommendation = useMemo(() => {
    if (!baseMatchInput) return null;
    if (primaryArchiveEntries.length === 0) return quickRecommendation;
    return resolveTargetRecommendation(
      { ...baseMatchInput, archive_entries: primaryArchiveEntries },
      objects,
      catalogEntries,
    );
  }, [baseMatchInput, catalogEntries, objects, primaryArchiveEntries, quickRecommendation]);

  useEffect(() => {
    if (objectOverrideManual) return;
    if (recommendation?.kind === 'object' && recommendation.object) {
      setSelectedObjectId(recommendation.object.id);
    } else if (recommendation?.kind === 'catalog') {
      setSelectedObjectId('');
    }
  }, [objectOverrideManual, recommendation]);

  const safeModeBlocked = useMemo(() => {
    if (!safeModeActive || !activeData) return false;
    if (activeData.is_nsfw) return true;
    const lowerName = activeData.name.toLowerCase();
    const lowerCat = (activeData.category_name ?? '').toLowerCase();
    return safetyKeywords.some((kw) => lowerName.includes(kw) || lowerCat.includes(kw));
  }, [safeModeActive, activeData, safetyKeywords]);

  const asyncBlockedError = useMemo(() => {
    if (!detail?.files?.length) return null;
    const failed = detail.files
      .map((file) => selectMatchingDownload(downloads, file))
      .find(
        (d) => d?.status === 'failed' && d.error_msg != null && isBlockedDownloadError(d.error_msg),
      );
    return failed?.error_msg ?? null;
  }, [detail, downloads]);
  const effectiveBlockedError = blockedError ?? asyncBlockedError;
  const images = useMemo(() => {
    const list: string[] = [];
    if (detail?.images?.length) list.push(...detail.images);
    else if (initialSummary?.images?.length) list.push(...initialSummary.images);
    if (list.length === 0 && activeData?.thumbnail_url) {
      list.push(activeData.thumbnail_url);
    }
    return Array.from(new Set(list));
  }, [detail, initialSummary, activeData]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (lightboxOpen) return;
        onClose();
        return;
      }
      if (images.length <= 1) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
      if (e.key === 'ArrowLeft') {
        e.preventDefault();
        setActiveImageIdx((i) => (i - 1 + images.length) % images.length);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        setActiveImageIdx((i) => (i + 1) % images.length);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onClose, images.length, lightboxOpen]);

  useEffect(() => {
    if (images.length <= 1) return;
    const targets = [
      images[(activeImageIdx + 1) % images.length],
      images[(activeImageIdx - 1 + images.length) % images.length],
    ];
    for (const src of targets) {
      if (!src) continue;
      const img = new Image();
      img.decoding = 'async';
      img.src = src;
    }
  }, [activeImageIdx, images]);

  const handleOpenInWebBrowser = async () => {
    const targetUrl = activeData?.profile_url || `https://gamebanana.com/mods/${modId}`;
    try {
      const label = await commands.browserOpenTab(targetUrl, null);
      const adopted = await adoptOpenedBrowserTab({
        label,
        url: targetUrl,
        title: activeData?.name || targetUrl,
        expectedGameId: gameId,
      });
      if (!adopted) return;
      useAppStore.getState().openBrowserWithReturn({
        view: 'discover',
        reason: 'mod-page',
        tabId: label,
      });
      onClose();
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleOpenExternal = async () => {
    const targetUrl = activeData?.profile_url || `https://gamebanana.com/mods/${modId}`;
    try {
      await commands.browserOpenExternally(targetUrl);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleDownloadFile = async (
    file: DiscoverFileEntryDto,
    action: DiscoverInstallAction = 'install',
    preConfirmedExclusive = false,
  ) => {
    if (!activeData) return;
    setInstallingFileId(file.id);
    setBlockedError(null);
    const chosenObj = objects.find((obj) => obj.id === selectedObjectId) ?? null;
    try {
      const queued = await downloadMutation.mutateAsync(
        buildDiscoverDownloadRequest({
          gameId,
          mod: activeData,
          file,
          fallbackThumbnailUrl: images[0] || null,
          preferredObjectId: selectedObjectId || null,
        }),
      );
      if (queued?.id) {
        trackDownload({
          downloadId: queued.id,
          gameId,
          modName: activeData.name,
          fileName: file.file_name,
          action,
          targetObjectId: chosenObj?.id ?? null,
          targetObjectName: chosenObj?.name ?? null,
          targetObjectFolderPath: chosenObj?.folder_path ?? null,
          catalogEntryKey:
            recommendation?.kind === 'catalog'
              ? (recommendation.catalogEntry?.entryKey ?? null)
              : null,
          catalogName:
            recommendation?.kind === 'catalog' ? (recommendation.catalogEntry?.name ?? null) : null,
          preConfirmedExclusive,
        });
      }
      toast.success(t('detail.queued_toast', { name: file.file_name }));
    } catch (err) {
      const msg = formatAppError(err);
      if (isBlockedDownloadError(msg)) {
        setBlockedError(msg);
      }
      toast.error(t('detail.failed_toast', { error: msg }));
    } finally {
      setInstallingFileId(null);
    }
  };

  const requestInstallFile = async (file: DiscoverFileEntryDto, action: DiscoverInstallAction) => {
    const requestId = ++preFlightRequestIdRef.current;
    const requestModId = modId;
    const requestModName = activeData?.name ?? '';
    if (file.contains_exe) {
      setPendingExeFile(file);
      return;
    }
    if (action === 'install_exclusive') {
      const chosenObj = objects.find((obj) => obj.id === selectedObjectId) ?? null;
      if (chosenObj?.folder_path) {
        let enabledModNames: string[];
        try {
          const enabled = await fetchEnabledModsUnderObject(gameId, chosenObj.folder_path);
          enabledModNames = enabled.map((m) => m.name);
        } catch {
          enabledModNames = [];
        }
        if (preFlightRequestIdRef.current !== requestId) return;
        setPendingExclusivePreFlight({
          modId: requestModId,
          modName: requestModName,
          file,
          objectName: chosenObj.name,
          enabledModNames,
        });
        return;
      }
    }
    void handleDownloadFile(file, action, false);
  };

  const latestRemoteEpoch = activeData ? activeData.date_updated || activeData.date_modified : 0;
  const effectiveHasUpdate =
    hasUpdate ||
    (latestDownloadedEpoch !== undefined && latestRemoteEpoch > latestDownloadedEpoch + 60);

  const isPanel = variant === 'panel';
  const bodyContent = (
    <>
      <DetailHeader
        modId={modId}
        activeData={activeData}
        detail={detail}
        isDownloaded={isDownloaded}
        installedModName={installedModName}
        hasUpdate={effectiveHasUpdate}
        avatarError={avatarError}
        linkPickerOpen={linkPicker.linkPickerOpen}
        compact={isPanel}
        closeButtonRef={closeButtonRef}
        onAvatarError={() => setAvatarError(true)}
        onToggleLinkPicker={() => linkPicker.setLinkPickerOpen((v) => !v)}
        onFilterByAuthor={onFilterByAuthor}
        onJumpToLibrary={onJumpToLibrary}
        onOpenInWebBrowser={() => void handleOpenInWebBrowser()}
        onOpenExternal={() => void handleOpenExternal()}
        onExpandModal={isPanel ? onExpandModal : undefined}
        onSelectPrevMod={onSelectPrevMod}
        onSelectNextMod={onSelectNextMod}
        hasPrevMod={hasPrevMod}
        hasNextMod={hasNextMod}
        onClose={onClose}
      />

      <div
        ref={bodyScrollRef}
        className={`custom-scrollbar flex-1 space-y-5 overflow-y-auto ${
          isPanel ? 'px-4 py-4' : 'px-6 py-5'
        }`}
      >
        {safeModeBlocked ? (
          <div
            data-testid="discover-detail-safemode-blocked"
            className="alert alert-warning text-xs"
          >
            <ShieldAlert className="h-4 w-4 shrink-0" />
            <div>
              <p className="font-semibold">{t('detail.safe_mode_blocked_title')}</p>
              <p className="opacity-80">{t('detail.safe_mode_blocked_desc')}</p>
            </div>
          </div>
        ) : (
          <>
            {linkPicker.linkPickerOpen && (
              <LocalModLinkPicker
                objects={objects}
                linkObjectPath={linkPicker.linkObjectPath}
                drillPath={linkPicker.linkDrillPath}
                linkSearch={linkPicker.linkSearch}
                loadingLocalMods={linkPicker.loadingLocalMods}
                loadingMore={linkPicker.loadingMoreLocalMods}
                hasMore={linkPicker.localModsCursor !== null}
                localMods={linkPicker.localMods}
                linkingModPath={linkPicker.linkingModPath}
                onChangeObjectPath={(path) => {
                  linkPicker.setLinkObjectPath(path);
                  linkPicker.setLinkDrillPath('');
                }}
                onChangeSearch={linkPicker.setLinkSearch}
                onOpenContainer={linkPicker.handleOpenLinkContainer}
                onNavigateUp={linkPicker.handleNavigateLinkUp}
                onLoadMore={() => void linkPicker.handleLoadMoreLocalMods()}
                onLinkNode={(node) => void linkPicker.handleLinkToLocalMod(node)}
                onClose={() => linkPicker.setLinkPickerOpen(false)}
              />
            )}

            {(detail?.is_withheld || detail?.is_trashed) && (
              <div className="alert alert-error text-xs">
                <AlertCircle className="h-4 w-4 shrink-0" aria-hidden="true" />
                <span>{t('detail.withheld_warning')}</span>
              </div>
            )}

            {activeData?.is_obsolete && (
              <div className="alert alert-warning text-xs">
                <AlertCircle className="h-4 w-4 shrink-0" aria-hidden="true" />
                <span>{t('detail.obsolete_warning')}</span>
              </div>
            )}

            {detail?.requirements && detail.requirements.length > 0 && (
              <DetailRequirementsSection
                requirements={detail.requirements}
                knownGbIds={knownGbIds}
              />
            )}

            <DetailImageGallery
              images={images}
              activeImageIdx={activeImageIdx}
              failedImages={failedImages}
              altText={activeData?.name || t('mod_preview_alt')}
              onSelectImage={setActiveImageIdx}
              onImageError={(src) => setFailedImages((prev) => ({ ...prev, [src]: true }))}
              onLightboxChange={setLightboxOpen}
            />

            <DetailDownloadsSection
              activeData={activeData}
              detail={detail}
              objects={objects}
              selectedObjectId={selectedObjectId}
              recommendation={recommendation}
              effectiveBlockedError={effectiveBlockedError}
              isLoading={isLoading}
              error={error}
              downloads={downloads}
              trackedInstalls={trackedInstalls}
              installingFileId={installingFileId}
              highlightFileId={highlightFileId}
              pausePending={pauseDownload.isPending}
              resumePending={resumeDownload.isPending}
              cancelPending={cancelDownload.isPending}
              onSelectObject={(value) => {
                setObjectOverrideManual(true);
                setSelectedObjectId(value);
              }}
              onOpenInWebBrowser={() => void handleOpenInWebBrowser()}
              onInstall={(targetFile, action) => void requestInstallFile(targetFile, action)}
              onPause={(id) => pauseDownload.mutate(id)}
              onResume={(id) => resumeDownload.mutate(id)}
              onCancel={(id) => cancelDownload.mutate(id)}
              onOpenModInbox={() => {
                setWorkspaceView('mod-inbox');
                onClose();
              }}
            />

            <DetailMetadataAccordions
              detail={detail}
              isLoading={isLoading}
              onFilterByTag={onFilterByTag}
              onClose={onClose}
            />
          </>
        )}
      </div>
    </>
  );

  return (
    <>
      {isPanel ? (
        <motion.aside
          key="discover-detail-panel"
          role="complementary"
          aria-labelledby="discover-detail-title"
          initial={prefersReducedMotion ? { opacity: 0 } : { opacity: 0, x: 16 }}
          animate={{ opacity: 1, x: 0 }}
          transition={{ duration: 0.16, ease: [0.23, 1, 0.32, 1] }}
          style={{ width: `${panelWidth}px` }}
          className={`relative flex h-full shrink-0 flex-col overflow-hidden border-l border-base-content/10 bg-base-100 ${
            isResizingPanel ? 'select-none' : ''
          }`}
        >
          {onResizePanel && (
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label={t('detail.resize_panel', 'Resize detail panel')}
              aria-valuenow={panelWidth}
              aria-valuemin={420}
              aria-valuemax={960}
              tabIndex={0}
              onPointerDown={handlePanelResizeStart}
              onDoubleClick={() => onResetPanelWidth?.()}
              onKeyDown={(e) => {
                if (e.key === 'ArrowLeft') {
                  e.preventDefault();
                  onResizePanel(panelWidth + 32);
                } else if (e.key === 'ArrowRight') {
                  e.preventDefault();
                  onResizePanel(panelWidth - 32);
                } else if (e.key === 'Home') {
                  e.preventDefault();
                  onResizePanel(420);
                } else if (e.key === 'End') {
                  e.preventDefault();
                  onResizePanel(960);
                }
              }}
              className={`absolute inset-y-0 left-0 z-30 w-1.5 cursor-col-resize transition-colors hover:bg-primary/40 focus-visible:bg-primary/60 focus-visible:outline-none ${
                isResizingPanel ? 'bg-primary/60' : 'bg-transparent'
              }`}
            />
          )}
          {bodyContent}
        </motion.aside>
      ) : (
        <dialog
          open
          className="modal modal-open bg-overlay-mask z-10000 backdrop-blur-sm"
          aria-modal="true"
          aria-labelledby="discover-detail-title"
          onClick={onClose}
          onCancel={(e) => {
            e.preventDefault();
            onClose();
          }}
        >
          <motion.div
            initial={prefersReducedMotion ? { opacity: 0 } : { opacity: 0, scale: 0.97 }}
            animate={{ opacity: 1, scale: 1 }}
            transition={{ duration: 0.16, ease: [0.23, 1, 0.32, 1] }}
            onClick={(e) => e.stopPropagation()}
            className="modal-box flex max-h-[88vh] w-full max-w-4xl flex-col overflow-hidden rounded-box border border-base-content/10 bg-base-100 p-0 shadow-none"
          >
            {bodyContent}
          </motion.div>
        </dialog>
      )}
      <ConfirmDialog
        open={pendingExeFile !== null}
        title={t('detail.contains_exe_confirm_title', 'Executable File Detected')}
        message={t('detail.contains_exe_confirm_message', {
          name: pendingExeFile?.file_name ?? '',
          defaultValue:
            'The archive "{{name}}" contains an executable (.exe) file. Only download and run files from authors you trust.',
        })}
        confirmLabel={t('detail.contains_exe_confirm_btn', 'Download Anyway')}
        danger
        onConfirm={() => {
          const target = pendingExeFile;
          setPendingExeFile(null);
          if (target) {
            void handleDownloadFile(target, 'download_only', false);
          }
        }}
        onCancel={() => setPendingExeFile(null)}
      />
      <DiscoverExclusiveConfirmModal
        open={pendingExclusivePreFlight !== null && pendingExclusivePreFlight.modId === modId}
        modName={pendingExclusivePreFlight?.modName ?? ''}
        objectName={pendingExclusivePreFlight?.objectName ?? ''}
        enabledModNames={pendingExclusivePreFlight?.enabledModNames ?? []}
        confirmLabel={t('exclusive.confirm_install_enable_only', 'Install & Enable Only This')}
        cancelLabel={t('detail.cancel', 'Cancel')}
        onConfirm={() => {
          const pending = pendingExclusivePreFlight;
          setPendingExclusivePreFlight(null);
          if (pending && pending.modId === modId) {
            void handleDownloadFile(pending.file, 'install_exclusive', true);
          }
        }}
        onCancel={() => setPendingExclusivePreFlight(null)}
      />
    </>
  );
}
