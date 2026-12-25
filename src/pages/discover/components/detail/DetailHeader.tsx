import { useEffect, useRef, useState, type RefObject } from 'react';
import {
  Bell,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Download,
  ExternalLink,
  Eye,
  FolderSearch,
  Globe,
  Heart,
  Link2,
  Maximize2,
  MessageSquare,
  MoreVertical,
  RefreshCw,
  ThumbsUp,
  User,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type DiscoverModDetailDto,
  type DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';

interface DetailHeaderProps {
  modId: number;
  activeData?: DiscoverModDetailDto | DiscoverModSummaryDto;
  detail?: DiscoverModDetailDto;
  isDownloaded: boolean;
  installedModName?: string | null;
  hasUpdate: boolean;
  avatarError: boolean;
  linkPickerOpen: boolean;
  compact?: boolean;
  closeButtonRef: RefObject<HTMLButtonElement | null>;
  onAvatarError: () => void;
  onToggleLinkPicker: () => void;
  onFilterByAuthor?: (authorId: number, authorName: string) => void;
  onJumpToLibrary?: (modName: string) => void;
  onOpenInWebBrowser: () => void;
  onOpenExternal: () => void;
  onExpandModal?: () => void;
  onSelectPrevMod?: () => void;
  onSelectNextMod?: () => void;
  hasPrevMod?: boolean;
  hasNextMod?: boolean;
  onClose: () => void;
}

export function DetailHeader({
  modId,
  activeData,
  detail,
  isDownloaded,
  installedModName,
  hasUpdate,
  avatarError,
  linkPickerOpen,
  compact = false,
  closeButtonRef,
  onAvatarError,
  onToggleLinkPicker,
  onFilterByAuthor,
  onJumpToLibrary,
  onOpenInWebBrowser,
  onOpenExternal,
  onExpandModal,
  onSelectPrevMod,
  onSelectNextMod,
  hasPrevMod = false,
  hasNextMod = false,
  onClose,
}: DetailHeaderProps) {
  const { t } = useTranslation('discover');
  const [moreOpen, setMoreOpen] = useState(false);
  const moreMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!moreOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!moreMenuRef.current?.contains(event.target as Node)) {
        setMoreOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        setMoreOpen(false);
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKeyDown, true);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown, true);
    };
  }, [moreOpen]);

  const avatarNode =
    activeData?.author_avatar && !avatarError ? (
      <img
        src={activeData.author_avatar}
        alt={activeData.author_name}
        onError={onAvatarError}
        className="h-4 w-4 rounded-full object-cover"
      />
    ) : (
      <User className="h-3.5 w-3.5 text-base-content/65" aria-hidden="true" />
    );

  return (
    <div
      className={`flex items-start justify-between gap-3 border-b border-base-content/10 bg-base-200 ${
        compact ? 'px-4 py-3' : 'px-6 py-4'
      }`}
    >
      <div className="min-w-0">
        <h2
          id="discover-detail-title"
          className={`truncate font-semibold text-base-content ${compact ? 'text-base' : 'text-lg'}`}
        >
          {activeData?.name || `Mod #${modId}`}
        </h2>
        <div className="mt-1.5 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-base-content/75 tabular-nums">
          <span className="font-medium text-primary">
            {activeData?.category_name || t('open_gb')}
            {activeData?.subcategory_name ? ` / ${activeData.subcategory_name}` : ''}
          </span>
          {activeData?.version && (
            <span className="font-mono text-base-content/70">
              v{activeData.version.replace(/^v/i, '')}
            </span>
          )}
          {activeData?.is_obsolete && (
            <span className="badge badge-xs badge-error">{t('obsolete_badge')}</span>
          )}
          {hasUpdate ? (
            <span className="badge badge-xs badge-warning gap-1">
              <RefreshCw className="h-3 w-3" />
              {t('update_badge')}
            </span>
          ) : isDownloaded ? (
            <span className="badge badge-xs badge-success gap-1">
              <CheckCircle2 className="h-3 w-3" />
              {t('downloaded_badge')}
            </span>
          ) : null}
          {activeData?.author_id && onFilterByAuthor ? (
            <button
              type="button"
              title={t('browse_author', { author: activeData.author_name })}
              onClick={() => {
                if (activeData.author_id) {
                  onFilterByAuthor(activeData.author_id, activeData.author_name);
                  onClose();
                }
              }}
              className="inline-flex cursor-pointer items-center gap-1.5 font-medium text-base-content hover:text-primary"
            >
              {avatarNode}
              <span className="underline decoration-base-content/25 underline-offset-2">
                {activeData.author_name || t('unknown_author')}
              </span>
            </button>
          ) : (
            <span className="inline-flex items-center gap-1.5">
              {avatarNode}
              {activeData?.author_name || t('unknown_author')}
            </span>
          )}
          {activeData && (
            <>
              <span
                className="inline-flex items-center gap-1"
                title={t('detail.likes', { count: activeData.like_count.toLocaleString() })}
              >
                <Heart className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                {compact
                  ? activeData.like_count.toLocaleString()
                  : t('detail.likes', { count: activeData.like_count.toLocaleString() })}
              </span>
              {activeData.download_count != null && (
                <span
                  className="inline-flex items-center gap-1"
                  title={t('detail.downloads_stat', {
                    count: activeData.download_count.toLocaleString(),
                  })}
                >
                  <Download className="h-3.5 w-3.5" aria-hidden="true" />
                  {compact
                    ? activeData.download_count.toLocaleString()
                    : t('detail.downloads_stat', {
                        count: activeData.download_count.toLocaleString(),
                      })}
                </span>
              )}
              <span
                className="inline-flex items-center gap-1"
                title={t('detail.views', { count: activeData.view_count.toLocaleString() })}
              >
                <Eye className="h-3.5 w-3.5" aria-hidden="true" />
                {compact
                  ? activeData.view_count.toLocaleString()
                  : t('detail.views', { count: activeData.view_count.toLocaleString() })}
              </span>
              <span
                className="inline-flex items-center gap-1"
                title={t('detail.comments', { count: activeData.post_count.toLocaleString() })}
              >
                <MessageSquare className="h-3.5 w-3.5" aria-hidden="true" />
                {compact
                  ? activeData.post_count.toLocaleString()
                  : t('detail.comments', { count: activeData.post_count.toLocaleString() })}
              </span>
              {!compact && detail?.subscriber_count != null && detail.subscriber_count > 0 && (
                <span className="inline-flex items-center gap-1">
                  <Bell className="h-3.5 w-3.5" aria-hidden="true" />
                  {t('detail.subscribers_stat', {
                    count: detail.subscriber_count.toLocaleString(),
                  })}
                </span>
              )}
              {!compact && detail?.thanks_count != null && detail.thanks_count > 0 && (
                <span className="inline-flex items-center gap-1">
                  <ThumbsUp className="h-3.5 w-3.5" aria-hidden="true" />
                  {t('detail.thanks_stat', {
                    count: detail.thanks_count.toLocaleString(),
                  })}
                </span>
              )}
            </>
          )}
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1">
        {(onSelectPrevMod || onSelectNextMod) && (
          <div className="mr-0.5 flex items-center gap-0.5">
            <button
              type="button"
              disabled={!hasPrevMod}
              onClick={onSelectPrevMod}
              title={t('detail.prev_mod', 'Previous mod')}
              aria-label={t('detail.prev_mod', 'Previous mod')}
              className="btn btn-sm btn-square btn-ghost disabled:opacity-35"
            >
              <ChevronLeft className="h-4 w-4 text-base-content/75" aria-hidden="true" />
            </button>
            <button
              type="button"
              disabled={!hasNextMod}
              onClick={onSelectNextMod}
              title={t('detail.next_mod', 'Next mod')}
              aria-label={t('detail.next_mod', 'Next mod')}
              className="btn btn-sm btn-square btn-ghost disabled:opacity-35"
            >
              <ChevronRight className="h-4 w-4 text-base-content/75" aria-hidden="true" />
            </button>
          </div>
        )}
        <div ref={moreMenuRef} className="relative">
          <button
            type="button"
            onClick={() => setMoreOpen((v) => !v)}
            title={t('detail.more_actions', 'More actions')}
            aria-label={t('detail.more_actions', 'More actions')}
            aria-haspopup="menu"
            aria-expanded={moreOpen}
            className={`btn btn-sm btn-square btn-ghost ${moreOpen ? 'btn-active' : ''}`}
          >
            <MoreVertical className="h-4 w-4 text-base-content/75" aria-hidden="true" />
          </button>
          {moreOpen && (
            <div
              role="menu"
              className="absolute right-0 z-30 mt-1.5 w-52 rounded-lg border border-base-content/15 bg-base-100 p-1 shadow-lg"
            >
              {isDownloaded && activeData && onJumpToLibrary && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMoreOpen(false);
                    onJumpToLibrary(installedModName || activeData.name);
                    onClose();
                  }}
                  className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs font-medium text-base-content transition-colors hover:bg-base-200"
                >
                  <FolderSearch className="h-3.5 w-3.5 shrink-0 text-success" aria-hidden="true" />
                  <span>{t('detail.show_in_library')}</span>
                </button>
              )}
              {typeof commands.discoverLinkLocalMod === 'function' && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMoreOpen(false);
                    onToggleLinkPicker();
                  }}
                  className={`flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs font-medium transition-colors hover:bg-base-200 ${
                    linkPickerOpen ? 'text-primary' : 'text-base-content'
                  }`}
                >
                  <Link2 className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
                  <span>{t('detail.link_local_mod', 'Link Local')}</span>
                </button>
              )}
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMoreOpen(false);
                  onOpenInWebBrowser();
                }}
                className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs font-medium text-base-content transition-colors hover:bg-base-200"
              >
                <Globe className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
                <span>{t('detail.open_web_browser')}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setMoreOpen(false);
                  onOpenExternal();
                }}
                className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs text-base-content/85 transition-colors hover:bg-base-200 hover:text-base-content"
              >
                <ExternalLink
                  className="h-3.5 w-3.5 shrink-0 text-base-content/70"
                  aria-hidden="true"
                />
                <span>{t('detail.open_page')}</span>
              </button>
            </div>
          )}
        </div>
        {onExpandModal && (
          <button
            type="button"
            onClick={onExpandModal}
            title={t('detail.expand_modal', 'Expand view')}
            aria-label={t('detail.expand_modal', 'Expand view')}
            className="btn btn-sm btn-square btn-ghost"
          >
            <Maximize2 className="h-3.5 w-3.5 text-base-content/75" aria-hidden="true" />
          </button>
        )}
        <button
          ref={closeButtonRef}
          type="button"
          onClick={onClose}
          aria-label={t('detail.close')}
          className="btn btn-sm btn-square btn-ghost ml-1 border border-base-content/10"
        >
          <X className="h-4 w-4" />
        </button>
      </div>
    </div>
  );
}
