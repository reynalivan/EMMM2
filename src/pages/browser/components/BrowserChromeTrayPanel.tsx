import { useEffect, useRef } from 'react';
import { Cookie, LockKeyhole, Search, TriangleAlert, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserTab } from '@/entities/browser';
import { LiquidSurface } from '@/shared/ui/liquid';
import { extractDownloadDomain } from '@/entities/browser';
import { BrowserTabContextMenu } from './BrowserTabBar';
import { BrowserToolbarMenu } from './BrowserToolbar';

export type BrowserChromeTray =
  | { kind: 'none' }
  | { kind: 'find' }
  | { kind: 'site-info' }
  | { kind: 'toolbar-menu' }
  | { kind: 'tab-context-menu'; tab: BrowserTab; anchorLeftPx: number };

interface BrowserChromeTrayPanelProps {
  chromeTray: BrowserChromeTray;
  findQuery: string;
  onFindQueryChange: (value: string) => void;
  onFindSubmit: () => void | Promise<void>;
  onCloseTray: () => void;
  activeTabId: string | null;
  activeTab: BrowserTab | undefined;
  adblockEnabled: boolean;
  canRestoreLastClosedTab: boolean;
  onChangeZoom: (zoom: number) => void | Promise<void>;
  onClearCache: () => void | Promise<void>;
  onClearCookiesAndSiteData: () => void | Promise<void>;
  onNewTab: () => void | Promise<void>;
  onOpenExternally: () => void | Promise<void>;
  onOpenFind: () => void;
  onOpenLibrary: (tab: 'bookmarks' | 'history') => void;
  onToggleAdblock: () => void | Promise<void>;
  onCloseTab: (id: string) => void | Promise<void>;
  onDuplicateTab: (id: string) => void | Promise<void>;
  onReloadTab: (id: string) => void | Promise<void>;
  onRestoreLastClosedTab: () => void | Promise<void>;
}

export function BrowserChromeTrayPanel({
  chromeTray,
  findQuery,
  onFindQueryChange,
  onFindSubmit,
  onCloseTray,
  activeTabId,
  activeTab,
  adblockEnabled,
  canRestoreLastClosedTab,
  onChangeZoom,
  onClearCache,
  onClearCookiesAndSiteData,
  onNewTab,
  onOpenExternally,
  onOpenFind,
  onOpenLibrary,
  onToggleAdblock,
  onCloseTab,
  onDuplicateTab,
  onReloadTab,
  onRestoreLastClosedTab,
}: BrowserChromeTrayPanelProps) {
  const { t } = useTranslation(['browser']);
  const floatingContentRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (chromeTray.kind === 'none' || chromeTray.kind === 'find') return;
    const frame = window.requestAnimationFrame(() => {
      const firstFocusable = floatingContentRef.current?.querySelector<HTMLElement>(
        'button:not([disabled]), [role="menuitem"]:not([disabled]), input:not([disabled])',
      );
      firstFocusable?.focus();
    });
    return () => window.cancelAnimationFrame(frame);
  }, [chromeTray.kind]);

  if (chromeTray.kind === 'none') {
    return null;
  }

  // Find bar stays inline above the live webview so search highlights update in real time.
  if (chromeTray.kind === 'find') {
    return (
      <div className="shrink-0 border-b border-base-300 bg-base-200/85 px-3 py-1.5">
        <div className="flex justify-end">
          <form
            className="flex flex-wrap items-center justify-end gap-1.5"
            onSubmit={(event) => {
              event.preventDefault();
              void onFindSubmit();
            }}
          >
            <div className="relative flex items-center">
              <Search
                size={13}
                className="pointer-events-none absolute left-2.5 text-base-content/50"
              />
              <input
                id="browser-find-input"
                autoFocus
                className="input input-sm input-bordered w-56 max-w-full pl-8 pr-7"
                placeholder={t('tabs.find_in_page')}
                value={findQuery}
                onChange={(event) => onFindQueryChange(event.target.value)}
              />
              {findQuery && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square absolute right-1"
                  aria-label={t('tabs.clear_find')}
                  onClick={() => onFindQueryChange('')}
                >
                  <X size={12} />
                </button>
              )}
            </div>
            <button className="btn btn-primary btn-sm" type="submit" disabled={!findQuery.trim()}>
              {t('tabs.find')}
            </button>
            <button
              className="btn btn-ghost btn-sm btn-square"
              type="button"
              onClick={onCloseTray}
              aria-label={t('tabs.close')}
            >
              <X size={14} />
            </button>
          </form>
        </div>
      </div>
    );
  }

  // Floating popovers layer cleanly over the frozen browser snapshot without shifting layout.
  return (
    <div className="absolute inset-0 z-30" onContextMenu={(event) => event.preventDefault()}>
      <button
        type="button"
        aria-label={t('tabs.close')}
        onClick={onCloseTray}
        className="absolute inset-0 h-full w-full cursor-default bg-transparent"
      />
      <div
        ref={floatingContentRef}
        className="pointer-events-none relative z-10 max-h-full overflow-y-auto p-2"
      >
        {chromeTray.kind === 'site-info' && activeTab && !activeTab.isNewTab && (
          <div
            role="dialog"
            aria-label={t('tabs.site_info')}
            className="pointer-events-auto ml-2 w-full max-w-sm"
          >
            <LiquidSurface
              liquidRole="overlay"
              className="rounded-box border border-base-content/10 shadow-lg"
            >
              <div className="space-y-3 p-3 text-xs">
                <div className="flex items-start justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-2">
                    {activeTab.url.startsWith('https://') ? (
                      <LockKeyhole size={15} className="shrink-0 text-success" />
                    ) : (
                      <TriangleAlert size={15} className="shrink-0 text-warning" />
                    )}
                    <div className="min-w-0">
                      <p className="truncate font-semibold text-base-content">
                        {extractDownloadDomain(activeTab.url) ?? activeTab.url}
                      </p>
                      <p className="text-base-content/60">
                        {activeTab.url.startsWith('https://')
                          ? t('tabs.secure_connection')
                          : t('tabs.insecure_connection')}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs btn-square shrink-0"
                    aria-label={t('tabs.close')}
                    onClick={onCloseTray}
                  >
                    <X size={13} />
                  </button>
                </div>
                <div className="flex flex-wrap items-center justify-end gap-1.5 border-t border-base-content/10 pt-2">
                  {(activeTab.zoom ?? 1) !== 1 && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs"
                      onClick={() => void onChangeZoom(1)}
                    >
                      {t('tabs.zoom_reset_percent', {
                        percent: Math.round((activeTab.zoom ?? 1) * 100),
                      })}
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs gap-1"
                    onClick={() => {
                      onCloseTray();
                      void onClearCookiesAndSiteData();
                    }}
                  >
                    <Cookie size={13} />
                    {t('tabs.clear_cookies_and_site_data')}
                  </button>
                </div>
              </div>
            </LiquidSurface>
          </div>
        )}
        {chromeTray.kind === 'toolbar-menu' && (
          <div className="flex justify-end">
            <div className="pointer-events-auto w-full max-w-xs">
              <BrowserToolbarMenu
                activeTabUrl={activeTab?.isNewTab ? null : (activeTab?.url ?? null)}
                activeZoom={activeTab?.zoom ?? 1}
                adblockEnabled={adblockEnabled}
                hasActiveWebview={Boolean(activeTabId) && !activeTab?.isNewTab}
                onChangeZoom={(zoom) => void onChangeZoom(zoom)}
                onClearCache={() => void onClearCache()}
                onClearCookiesAndSiteData={() => void onClearCookiesAndSiteData()}
                onClose={onCloseTray}
                onNewTab={onNewTab}
                onOpenExternally={() => void onOpenExternally()}
                onOpenFind={onOpenFind}
                onOpenLibrary={onOpenLibrary}
                onToggleAdblock={() => void onToggleAdblock()}
              />
            </div>
          </div>
        )}
        {chromeTray.kind === 'tab-context-menu' && (
          <div
            className="pointer-events-auto w-full max-w-xs"
            style={{ marginLeft: chromeTray.anchorLeftPx }}
          >
            <BrowserTabContextMenu
              tab={chromeTray.tab}
              canRestoreLastClosedTab={canRestoreLastClosedTab}
              onClose={onCloseTray}
              onCloseTab={(id) => void onCloseTab(id)}
              onDuplicateTab={(id) => void onDuplicateTab(id)}
              onReloadTab={(id) => void onReloadTab(id)}
              onRestoreLastClosedTab={() => void onRestoreLastClosedTab()}
            />
          </div>
        )}
      </div>
    </div>
  );
}
