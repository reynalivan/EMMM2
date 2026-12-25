'use no memo';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Compass, Gamepad2, Layers, Search, Settings, X, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import {
  rankQuickSwitcherItems,
  type QuickSwitcherItem,
  type QuickSwitcherKind,
} from './searchIndex';
import { useQuickSwitcherShortcut } from './useQuickSwitcherShortcut';

export type QuickSwitcherRouteId =
  | 'dashboard'
  | 'mods'
  | 'mod-inbox'
  | 'collections'
  | 'discover'
  | 'browser'
  | 'downloads'
  | 'storage-optimizer'
  | 'diagnostics'
  | 'mod-conflicts'
  | 'folder-conflicts'
  | 'settings';

export type QuickSwitcherSettingsTabId =
  | 'general'
  | 'games'
  | 'catalog'
  | 'browser'
  | 'privacy'
  | 'hotkeys'
  | 'keyviewer'
  | 'ai'
  | 'maintenance'
  | 'integrations'
  | 'logs';

export interface QuickSwitcherAction {
  id: string;
  label: string;
  keywords?: string[];
  isSafe?: boolean;
  onSelect: () => void;
}

export interface QuickSwitcherModalProps {
  activeGameId: string | null;
  actions?: QuickSwitcherAction[];
  onNavigateView: (view: QuickSwitcherRouteId) => void;
  onNavigateSettingsTab: (tab: QuickSwitcherSettingsTabId) => void;
  onSwitchGame: (gameId: string) => void;
}

const WORKSPACE_ROUTES: Array<{ view: QuickSwitcherRouteId; keywords: string[] }> = [
  { view: 'dashboard', keywords: ['home', 'beranda', '概览'] },
  { view: 'mods', keywords: ['library', 'explorer', 'mod'] },
  { view: 'mod-inbox', keywords: ['import', 'staging', 'drop'] },
  { view: 'collections', keywords: ['presets', 'loadout', 'koleksi'] },
  { view: 'discover', keywords: ['gamebanana', 'browse', 'unduh'] },
  { view: 'browser', keywords: ['web', 'gb'] },
  { view: 'downloads', keywords: ['queue', 'unduhan'] },
  { view: 'storage-optimizer', keywords: ['dedup', 'cold storage', 'dds'] },
  { view: 'diagnostics', keywords: ['health', 'libraries', 'orfix', 'texfx', 'repair', 'clean'] },
  { view: 'mod-conflicts', keywords: ['clash', 'konflik', 'bisect'] },
  { view: 'folder-conflicts', keywords: ['duplicate folder'] },
  { view: 'settings', keywords: ['config', 'pengaturan', '设置'] },
];

const SETTINGS_TABS: Array<{ tab: QuickSwitcherSettingsTabId; keywords: string[] }> = [
  { tab: 'general', keywords: ['theme', 'language', 'tema'] },
  { tab: 'games', keywords: ['xxmi', 'path', 'executable'] },
  { tab: 'catalog', keywords: ['pack', 'hash'] },
  { tab: 'browser', keywords: ['adblock', 'download'] },
  { tab: 'privacy', keywords: ['safe mode', 'pin'] },
  { tab: 'hotkeys', keywords: ['gamepad', 'f5', 'overlay', 'shortcuts'] },
  { tab: 'keyviewer', keywords: ['hud', 'overlay', 'keysheet', 'f7'] },
  { tab: 'ai', keywords: ['translate', 'provider'] },
  { tab: 'maintenance', keywords: ['backup', 'empty', 'cold'] },
  { tab: 'integrations', keywords: ['viewer', 'external'] },
  { tab: 'logs', keywords: ['diagnostics', 'debug'] },
];

function iconFor(kind: QuickSwitcherKind) {
  switch (kind) {
    case 'game':
      return Gamepad2;
    case 'collection':
      return Layers;
    case 'settings':
      return Settings;
    case 'action':
      return Zap;
    default:
      return Compass;
  }
}

export function QuickSwitcherModal({
  activeGameId,
  actions,
  onNavigateView,
  onNavigateSettingsTab,
  onSwitchGame,
}: QuickSwitcherModalProps) {
  const { t } = useTranslation('common');
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const { settings } = useSettings();
  const safeModeActive = Boolean(
    activeGameId && settings?.safety?.runtime_safe_mode_by_game?.[activeGameId],
  );

  const close = useCallback(() => {
    setOpen(false);
    setQuery('');
    setActiveIndex(0);
  }, []);

  const toggle = useCallback(() => {
    setOpen((prev) => {
      if (prev) {
        setQuery('');
        setActiveIndex(0);
      }
      return !prev;
    });
  }, []);

  useQuickSwitcherShortcut(toggle);

  useEffect(() => {
    if (!open) return;
    const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [open]);

  const baseItems = useMemo<QuickSwitcherItem[]>(() => {
    const views: QuickSwitcherItem[] = WORKSPACE_ROUTES.map((route) => ({
      id: `view:${route.view}`,
      kind: 'view',
      label: t(`quick_switcher.routes.${route.view}`),
      keywords: [route.view, ...route.keywords],
      isSafe: true,
      onSelect: () => {
        onNavigateView(route.view);
        close();
      },
    }));

    const tabs: QuickSwitcherItem[] = SETTINGS_TABS.map((entry) => ({
      id: `settings:${entry.tab}`,
      kind: 'settings',
      label: t(`quick_switcher.tabs.${entry.tab}`),
      keywords: [entry.tab, ...entry.keywords],
      isSafe: true,
      onSelect: () => {
        onNavigateView('settings');
        onNavigateSettingsTab(entry.tab);
        close();
      },
    }));

    const games: QuickSwitcherItem[] = (settings?.games ?? []).map((game) => ({
      id: `game:${game.id}`,
      kind: 'game',
      label: game.name,
      subtitle: t('quick_switcher.switch_game'),
      keywords: [game.id, 'game'],
      isSafe: true,
      onSelect: () => {
        onSwitchGame(game.id);
        close();
      },
    }));

    const quickActions: QuickSwitcherItem[] = (actions ?? []).map((action) => ({
      id: `action:${action.id}`,
      kind: 'action',
      label: action.label,
      keywords: action.keywords,
      isSafe: action.isSafe ?? true,
      onSelect: () => {
        action.onSelect();
        close();
      },
    }));

    return [...quickActions, ...views, ...games, ...tabs];
  }, [actions, close, onNavigateSettingsTab, onNavigateView, onSwitchGame, settings?.games, t]);

  const results = useMemo(
    () => rankQuickSwitcherItems(baseItems, query, { safeModeActive, limit: 100 }),
    [baseItems, query, safeModeActive],
  );

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: results.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 40,
    overscan: 6,
  });

  useEffect(() => {
    if (open && results.length > 0) {
      rowVirtualizer.scrollToIndex(activeIndex, { align: 'auto' });
    }
  }, [activeIndex, open, results.length, rowVirtualizer]);

  if (!open) return null;

  const activeItem = results[activeIndex];
  const handleKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
      return;
    }
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActiveIndex((idx) => Math.min(Math.max(0, results.length - 1), idx + 1));
      return;
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((idx) => Math.max(0, idx - 1));
      return;
    }
    if (event.key === 'Enter' && activeItem) {
      event.preventDefault();
      activeItem.onSelect();
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-start justify-center bg-black/50 px-4 pt-[12vh] backdrop-blur-xs"
      onClick={close}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('quick_switcher.title')}
        className="w-full max-w-xl overflow-hidden rounded-xl border border-base-content/15 bg-base-100 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-base-content/10 px-3 py-2.5">
          <Search size={16} className="shrink-0 text-base-content/50" aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls="quick-switcher-listbox"
            aria-activedescendant={activeItem ? `qs-opt-${activeItem.id}` : undefined}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder={t('quick_switcher.placeholder')}
            className="w-full bg-transparent text-sm text-base-content outline-none placeholder:text-base-content/40"
          />
          <button
            type="button"
            className="btn btn-circle btn-ghost btn-xs"
            onClick={close}
            aria-label={t('actions.close')}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>

        <div
          id="quick-switcher-listbox"
          ref={listRef}
          role="listbox"
          className="max-h-80 overflow-y-auto p-1.5"
        >
          {results.length === 0 ? (
            <div className="py-8 text-center text-xs text-base-content/50">
              {t('quick_switcher.empty')}
            </div>
          ) : (
            <div
              className="relative w-full"
              style={{ height: `${rowVirtualizer.getTotalSize()}px` }}
            >
              {rowVirtualizer.getVirtualItems().map((virtualRow) => {
                const item = results[virtualRow.index];
                if (!item) return null;
                const Icon = iconFor(item.kind);
                const selected = virtualRow.index === activeIndex;
                return (
                  <button
                    key={item.id}
                    id={`qs-opt-${item.id}`}
                    type="button"
                    role="option"
                    aria-selected={selected}
                    style={{
                      position: 'absolute',
                      top: 0,
                      left: 0,
                      width: '100%',
                      transform: `translateY(${virtualRow.start}px)`,
                    }}
                    className={`flex h-10 items-center justify-between rounded-lg px-3 text-left text-sm transition-colors ${
                      selected
                        ? 'bg-primary text-primary-content'
                        : 'text-base-content hover:bg-base-200'
                    }`}
                    onMouseEnter={() => setActiveIndex(virtualRow.index)}
                    onClick={item.onSelect}
                  >
                    <span className="flex min-w-0 items-center gap-2.5">
                      <Icon size={15} className="shrink-0 opacity-80" aria-hidden="true" />
                      <span className="truncate font-medium">{item.label}</span>
                    </span>
                    <span
                      className={`badge badge-xs shrink-0 uppercase ${
                        selected
                          ? 'badge-ghost text-primary-content/80'
                          : 'badge-outline opacity-60'
                      }`}
                    >
                      {t(`quick_switcher.kind_${item.kind}`)}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}
