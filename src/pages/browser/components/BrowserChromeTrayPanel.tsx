import { useTranslation } from 'react-i18next';
import type { BrowserTab } from '@/entities/browser';
import { BrowserTabContextMenu } from './BrowserTabBar';
import { BrowserToolbarMenu } from './BrowserToolbar';

export type BrowserChromeTray =
  | { kind: 'none' }
  | { kind: 'find' }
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

  if (chromeTray.kind === 'none') {
    return null;
  }

  return (
    <div className="shrink-0 border-b border-base-300 bg-base-200/70 p-2">
      <div className="max-h-[min(24rem,50dvh)] overflow-y-auto">
        {chromeTray.kind === 'find' && (
          <div className="flex justify-end">
            <form
              className="flex flex-wrap justify-end gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                void onFindSubmit();
              }}
            >
              <input
                id="browser-find-input"
                autoFocus
                className="input input-sm input-bordered w-56 max-w-full"
                placeholder={t('tabs.find_in_page')}
                value={findQuery}
                onChange={(event) => onFindQueryChange(event.target.value)}
              />
              <button className="btn btn-primary btn-sm" type="submit">
                {t('tabs.find')}
              </button>
              <button className="btn btn-ghost btn-sm" type="button" onClick={onCloseTray}>
                {t('tabs.close')}
              </button>
            </form>
          </div>
        )}
        {chromeTray.kind === 'toolbar-menu' && (
          <div className="flex justify-end">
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
        )}
        {chromeTray.kind === 'tab-context-menu' && (
          <div style={{ marginLeft: chromeTray.anchorLeftPx }}>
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
