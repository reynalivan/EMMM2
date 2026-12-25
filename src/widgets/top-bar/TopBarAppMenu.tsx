import { createPortal } from 'react-dom';
import type { RefObject } from 'react';
import {
  Compass,
  Copy,
  Download,
  FolderOpen,
  Globe,
  Inbox,
  LayoutGrid,
  Layers,
  Settings,
  ShieldCheck,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { useAppStore } from '@/app/store';
import { LiquidSurface } from '@/shared/ui/liquid';

export const APP_MENU_WIDTH_PX = 224;
export const APP_MENU_GAP_PX = 8;

export interface AppMenuPosition {
  left: number;
  top: number;
}

type WorkspaceView = ReturnType<typeof useAppStore.getState>['workspaceView'];

interface TopBarAppMenuProps {
  open: boolean;
  position: AppMenuPosition | null;
  menuOverlayRef: RefObject<HTMLDivElement | null>;
  workspaceView: WorkspaceView;
  availableUpdateVersion?: string;
  onSelectView: (view: WorkspaceView) => void;
  onClose: () => void;
}

export function TopBarAppMenu({
  open,
  position,
  menuOverlayRef,
  workspaceView,
  availableUpdateVersion,
  onSelectView,
  onClose,
}: TopBarAppMenuProps) {
  const { t } = useTranslation(['layout']);

  if (!open || !position || typeof document === 'undefined') {
    return null;
  }

  const navGroups = [
    {
      key: 'workspace' as const,
      items: [
        { id: 'dashboard' as const, icon: LayoutGrid, label: t('nav.dashboard') },
        { id: 'mods' as const, icon: FolderOpen, label: t('nav.mods_manager') },
        { id: 'mod-inbox' as const, icon: Inbox, label: t('nav.mod_inbox') },
        { id: 'collections' as const, icon: Layers, label: t('nav.collections') },
      ],
    },
    {
      key: 'online' as const,
      items: [
        { id: 'discover' as const, icon: Compass, label: t('nav.discover') },
        { id: 'browser' as const, icon: Globe, label: t('nav.web_browser') },
        { id: 'downloads' as const, icon: Download, label: t('nav.downloads') },
      ],
    },
    {
      key: 'system' as const,
      items: [
        { id: 'diagnostics' as const, icon: ShieldCheck, label: t('nav.diagnostics') },
        { id: 'storage-optimizer' as const, icon: Copy, label: t('nav.storage_optimizer') },
        { id: 'settings' as const, icon: Settings, label: t('nav.settings') },
      ],
    },
  ];

  return createPortal(
    <div
      ref={menuOverlayRef}
      className="fixed z-[var(--workspace-layer-popover)] w-56 overflow-y-auto"
      style={{
        left: position.left,
        top: position.top,
        maxHeight: `calc(100dvh - ${position.top + APP_MENU_GAP_PX}px)`,
      }}
    >
      <LiquidSurface
        liquidRole="overlay"
        data-testid="app-menu-overlay"
        className="app-menu-overlay w-full rounded-xl shadow-sm"
        contentClassName="p-2"
      >
        <div className="flex flex-col gap-2">
          {navGroups.map((group) => (
            <div key={group.key} className="flex flex-col gap-0.5">
              <span className="px-3 pt-1 text-[10px] font-semibold uppercase tracking-wider text-base-content/45">
                {t(`nav.groups.${group.key}`)}
              </span>
              {group.items.map((item) => {
                const Icon = item.icon;
                const isActive = workspaceView === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    data-testid={`nav-${item.id}`}
                    onClick={() => {
                      onSelectView(item.id);
                      onClose();
                    }}
                    className={`group flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left transition-colors ${
                      isActive ? 'bg-base-content/8' : 'hover:bg-base-300/60'
                    }`}
                  >
                    <div
                      className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${
                        isActive ? 'text-base-content' : 'text-base-content/55'
                      }`}
                    >
                      <Icon size={15} />
                    </div>
                    <span
                      className={`flex flex-1 items-center justify-between text-sm font-medium transition-colors ${
                        isActive
                          ? 'text-base-content'
                          : 'text-base-content/80 group-hover:text-base-content'
                      }`}
                    >
                      <span>{item.label}</span>
                      {item.id === 'settings' && availableUpdateVersion && (
                        <span
                          aria-label={`Update ${availableUpdateVersion}`}
                          className="h-2 w-2 rounded-full bg-primary"
                        />
                      )}
                    </span>
                  </button>
                );
              })}
            </div>
          ))}
        </div>
      </LiquidSurface>
    </div>,
    document.body,
  );
}
