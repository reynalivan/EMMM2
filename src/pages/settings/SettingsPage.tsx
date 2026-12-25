import { formatAppError } from '../../shared/lib/appError';
import { Fragment, useEffect, useMemo, useState, type ComponentType, type ReactNode } from 'react';
import {
  Coffee,
  Gamepad2,
  Keyboard,
  Monitor,
  Search,
  Shield,
  SlidersHorizontal,
  PlugZap,
  Wrench,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { useToastStore } from '@/shared/ui/toast';
import GamesTab from './components/tabs/GamesTab';
import PrivacyTab from './components/tabs/PrivacyTab';
import MaintenanceTab from './components/tabs/MaintenanceTab';
import GeneralTab from './components/tabs/GeneralTab';
import HotkeyTab from './components/tabs/HotkeyTab';
import BrowserTab from './components/tabs/BrowserTab';
import ExtensionsTab from './components/tabs/ExtensionsTab';

const SUPPORT_URL = 'https://ko-fi.com/reynalivan';
import {
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';

interface TabLeaf {
  id: string;
  Component: ComponentType;
}

interface SettingsSectionDef {
  id: string;
  group: 'core' | 'system';
  labelKey: string;
  fallbackLabel: string;
  Icon: ComponentType<{ size?: number; className?: string }>;
  children: readonly TabLeaf[];
}

function KeyViewerTab() {
  return <HotkeyTab mode="keyviewer" />;
}

function SafetyAndBrowserTab() {
  return (
    <div className="space-y-6">
      <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
        <PrivacyTab />
      </div>
      <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
        <BrowserTab />
      </div>
    </div>
  );
}

const SECTIONS: readonly SettingsSectionDef[] = [
  {
    id: 'general',
    group: 'core',
    labelKey: 'tabs.general',
    fallbackLabel: 'General',
    Icon: SlidersHorizontal,
    children: [{ id: 'general', Component: GeneralTab }],
  },
  {
    id: 'games',
    group: 'core',
    labelKey: 'tabs.games',
    fallbackLabel: 'Games',
    Icon: Gamepad2,
    children: [{ id: 'games', Component: GamesTab }],
  },
  {
    id: 'hotkeys',
    group: 'core',
    labelKey: 'tabs.hotkeys',
    fallbackLabel: 'Hotkeys',
    Icon: Keyboard,
    children: [{ id: 'hotkeys', Component: HotkeyTab }],
  },
  {
    id: 'keyviewer',
    group: 'core',
    labelKey: 'tabs.keyviewer',
    fallbackLabel: 'KeyViewer HUD',
    Icon: Monitor,
    children: [{ id: 'keyviewer', Component: KeyViewerTab }],
  },
  {
    id: 'privacy',
    group: 'system',
    labelKey: 'tabs.safety_short',
    fallbackLabel: 'Safety',
    Icon: Shield,
    children: [{ id: 'privacy', Component: SafetyAndBrowserTab }],
  },
  {
    id: 'integrations',
    group: 'system',
    labelKey: 'groups.extensions',
    fallbackLabel: 'Extensions',
    Icon: PlugZap,
    children: [{ id: 'integrations', Component: ExtensionsTab }],
  },
  {
    id: 'maintenance',
    group: 'system',
    labelKey: 'tabs.maintenance',
    fallbackLabel: 'Maintenance',
    Icon: Wrench,
    children: [{ id: 'maintenance', Component: MaintenanceTab }],
  },
];

const GROUP_ORDER = ['core', 'system'] as const;

type LeafTabId =
  | 'general'
  | 'games'
  | 'hotkeys'
  | 'keyviewer'
  | 'privacy'
  | 'browser'
  | 'integrations'
  | 'catalog'
  | 'ai'
  | 'maintenance'
  | 'logs';

function findSectionForTab(tabId: string): SettingsSectionDef {
  return (
    SECTIONS.find((section) => section.children.some((child) => child.id === tabId)) ?? SECTIONS[0]
  );
}

function resolveTab(tab: string): LeafTabId {
  if (tab === 'catalog' || tab === 'ai') return 'integrations';
  if (tab === 'logs') return 'maintenance';
  if (tab === 'browser') return 'privacy';
  for (const section of SECTIONS) {
    if (section.children.some((child) => child.id === tab)) {
      return tab as LeafTabId;
    }
  }
  return 'general';
}

export default function SettingsPage() {
  const { t } = useTranslation(['settings', 'common']);
  const requestedTab = useAppStore((state) => state.settingsTab);
  const savedTab = requestedTab as string;
  const persistActiveTab = useAppStore((state) => state.setSettingsTab);
  const { isLoading, error } = useSettings();
  const addToast = useToastStore((state) => state.addToast);
  const [activeTab, setActiveTab] = useState<LeafTabId>(() => resolveTab(savedTab));
  const [tabQuery, setTabQuery] = useState('');

  const handleOpenSupport = async () => {
    try {
      await commands.browserOpenExternally(SUPPORT_URL);
    } catch (cause) {
      addToast('error', t('general.support.open_failed', { error: formatAppError(cause) }));
    }
  };

  const activeSection = useMemo(() => findSectionForTab(activeTab), [activeTab]);

  const groupedSections = useMemo(() => {
    const normalized = tabQuery.trim().toLowerCase();
    const visible = normalized
      ? SECTIONS.filter((section) => {
          const sectionLabel = t(section.labelKey, section.fallbackLabel).toLowerCase();
          if (sectionLabel.includes(normalized) || section.id.includes(normalized)) return true;
          return section.children.some(
            (child) =>
              t(`tabs.${child.id}`).toLowerCase().includes(normalized) ||
              child.id.includes(normalized),
          );
        })
      : SECTIONS;
    return GROUP_ORDER.map((group) => ({
      group,
      items: visible.filter((section) => section.group === group),
    })).filter((entry) => entry.items.length > 0);
  }, [t, tabQuery]);

  useEffect(() => {
    if (savedTab === 'updates') {
      setActiveTab('general');
      persistActiveTab?.('general');
      return;
    }
    setActiveTab(resolveTab(savedTab));
  }, [persistActiveTab, savedTab]);

  const handleTabChange = (tab: LeafTabId) => {
    setActiveTab(tab);
    persistActiveTab?.(tab);
  };

  if (isLoading)
    return (
      <div className="h-full overflow-hidden bg-base-100" role="status" aria-busy="true">
        <WorkspacePanelSkeleton variant="settings" />
        <span className="sr-only">{t('common:status.loading')}</span>
      </div>
    );
  if (error)
    return (
      <div className="p-10 pt-[calc(var(--workspace-topbar-height)+2.5rem)] text-center text-error">
        {t('common:status.error')}: {formatAppError(error)}
      </div>
    );

  const ActiveTabComponent =
    activeSection.children.find((child) => child.id === activeTab)?.Component ?? GeneralTab;

  return (
    <WorkspacePageFrame data-testid="settings-page">
      <div className="border-b border-base-300 px-4 pb-3 pt-[calc(var(--workspace-topbar-height)+0.75rem)] md:hidden">
        <label className="sr-only" htmlFor="settings-section-select">
          {t('page.title')}
        </label>
        <select
          id="settings-section-select"
          className="select select-sm select-bordered w-full bg-base-100"
          value={activeSection.id}
          onChange={(event) => handleTabChange(resolveTab(event.target.value))}
        >
          {SECTIONS.map((section) => (
            <option key={section.id} value={section.id}>
              {t(section.labelKey, section.fallbackLabel)}
            </option>
          ))}
        </select>
      </div>

      <div className="flex flex-1 min-h-0 overflow-hidden">
        <aside className="workspace-scroll-owner hidden w-52 shrink-0 flex-col overflow-y-auto border-r border-base-300 bg-base-200/15 px-2 pb-3 pt-[calc(var(--workspace-topbar-height)+0.75rem)] md:flex">
          <label className="relative mb-2 block px-1">
            <Search
              size={13}
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-base-content/45"
              aria-hidden="true"
            />
            <input
              type="search"
              value={tabQuery}
              onChange={(event) => setTabQuery(event.target.value)}
              placeholder={t('groups.search_placeholder')}
              aria-label={t('groups.search_placeholder')}
              className="input input-xs h-7 w-full border-base-content/10 bg-base-100/70 pl-7 text-xs placeholder:text-base-content/40"
            />
          </label>
          {groupedSections.length === 0 ? (
            <p className="px-2 py-3 text-xs text-base-content/55">{t('groups.search_empty')}</p>
          ) : (
            <div className="flex flex-col gap-3">
              {groupedSections.map(({ group, items }) => (
                <div key={group} className="flex flex-col gap-1">
                  <span className="px-2 text-[10px] font-semibold uppercase tracking-wider text-base-content/45">
                    {t(`groups.${group}`)}
                  </span>
                  <ul className="menu w-full gap-0.5 p-0">
                    {items.map((section) => (
                      <Fragment key={section.id}>
                        <li>
                          <SettingsTabButton
                            active={activeSection.id === section.id}
                            testId={`settings-tab-${section.id}`}
                            label={t(section.labelKey, section.fallbackLabel)}
                            icon={<section.Icon size={16} className="shrink-0" />}
                            onClick={() => handleTabChange(section.children[0].id as LeafTabId)}
                          />
                        </li>
                      </Fragment>
                    ))}
                  </ul>
                </div>
              ))}
            </div>
          )}
          <div className="mt-auto border-t border-base-300/70 pt-2">
            <button
              type="button"
              className="flex h-9 w-full items-center gap-2.5 rounded-md px-3 text-sm text-base-content/70 transition-colors duration-150 hover:bg-base-content/5 hover:text-base-content"
              onClick={() => void handleOpenSupport()}
            >
              <Coffee size={16} className="shrink-0" aria-hidden="true" />
              <span className="truncate">{t('general.support.action', 'Buy me a coffee')}</span>
            </button>
          </div>
        </aside>

        <main className="relative flex min-w-0 flex-1 flex-col">
          <WorkspacePageContent density="form" className="pb-7 sm:pb-9">
            {activeSection.children.length > 1 && (
              <div
                role="tablist"
                aria-label={t(activeSection.labelKey, activeSection.fallbackLabel)}
                className="tabs tabs-box tabs-sm mb-5 w-fit bg-base-200/70 p-1"
              >
                {activeSection.children.map((child) => (
                  <button
                    key={child.id}
                    type="button"
                    role="tab"
                    data-testid={`settings-subtab-${child.id}`}
                    aria-selected={activeTab === child.id}
                    className={`tab h-8 px-3 text-xs ${
                      activeTab === child.id
                        ? 'tab-active font-medium text-base-content'
                        : 'text-base-content/65 hover:text-base-content'
                    }`}
                    onClick={() => handleTabChange(child.id as LeafTabId)}
                  >
                    {t(`tabs.${child.id}`)}
                  </button>
                ))}
              </div>
            )}
            <ActiveTabComponent />
          </WorkspacePageContent>
        </main>
      </div>
    </WorkspacePageFrame>
  );
}

function SettingsTabButton({
  active,
  testId,
  label,
  icon,
  onClick,
}: {
  active: boolean;
  testId: string;
  label: string;
  icon: ReactNode;
  onClick: () => void;
}) {
  const button = (
    <button
      data-testid={testId}
      aria-current={active ? 'page' : undefined}
      className={`relative flex h-9 w-full items-center gap-2.5 rounded-md px-3 text-sm transition-colors duration-150 ${
        active
          ? 'bg-base-content/7 font-medium text-base-content before:absolute before:inset-y-2 before:left-0 before:w-0.5 before:rounded-full before:bg-primary'
          : 'text-base-content/65 hover:bg-base-content/4 hover:text-base-content'
      }`}
      onClick={onClick}
    >
      {icon}
      {label}
    </button>
  );

  return button;
}
