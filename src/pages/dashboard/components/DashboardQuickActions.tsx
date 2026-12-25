import { Compass, Download, FolderOpen, Globe, Inbox } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceView } from '@/app/store';

interface DashboardQuickActionsProps {
  setWorkspaceView: (view: WorkspaceView) => void;
  availableUpdatesCount?: number;
}

export function DashboardQuickActions({
  setWorkspaceView,
  availableUpdatesCount = 0,
}: DashboardQuickActionsProps) {
  const { t } = useTranslation('dashboard');

  return (
    <div className="grid grid-cols-1 gap-5 lg:grid-cols-[2fr_3fr]">
      <section className="space-y-3" aria-labelledby="dashboard-manage-heading">
        <h2 id="dashboard-manage-heading" className="text-base font-semibold">
          {t('sections.manage_mods')}
        </h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <ActionTile
            label={t('actions.mods_manager')}
            description={t('actions.mods_manager_desc')}
            icon={<FolderOpen size={22} strokeWidth={1.75} aria-hidden="true" />}
            featured
            onClick={() => setWorkspaceView('mods')}
          />
          <ActionTile
            label={t('actions.mod_inbox')}
            description={t('actions.mod_inbox_desc')}
            icon={<Inbox size={22} strokeWidth={1.75} aria-hidden="true" />}
            onClick={() => setWorkspaceView('mod-inbox')}
          />
        </div>
      </section>

      <section className="space-y-3" aria-labelledby="dashboard-discover-heading">
        <h2 id="dashboard-discover-heading" className="text-base font-semibold">
          {t('sections.discover')}
        </h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <ActionTile
            label={t('actions.discover')}
            description={t('actions.discover_desc')}
            icon={<Compass size={22} strokeWidth={1.75} aria-hidden="true" />}
            badgeCount={availableUpdatesCount}
            onClick={() => setWorkspaceView('discover')}
          />
          <ActionTile
            label={t('actions.browser', 'Browser')}
            description={t('actions.browser_desc', 'Browse mod sites')}
            icon={<Globe size={22} strokeWidth={1.75} aria-hidden="true" />}
            onClick={() => setWorkspaceView('browser')}
          />
          <ActionTile
            label={t('actions.downloads')}
            description={t('actions.downloads_desc')}
            icon={<Download size={22} strokeWidth={1.75} aria-hidden="true" />}
            onClick={() => setWorkspaceView('downloads')}
          />
        </div>
      </section>
    </div>
  );
}

function ActionTile({
  label,
  description,
  icon,
  featured = false,
  badgeCount = 0,
  onClick,
}: {
  label: string;
  description: string;
  icon: ReactNode;
  featured?: boolean;
  badgeCount?: number;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      className={`group flex min-h-32 w-full flex-col items-start justify-between gap-4 rounded-2xl border p-5 text-left transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2 active:scale-[0.99] ${
        featured
          ? 'border-primary/45 bg-primary/12 hover:border-primary/70 hover:bg-primary/18'
          : 'border-base-content/10 bg-base-200/60 hover:border-base-content/25 hover:bg-base-200'
      }`}
      onClick={onClick}
    >
      <div className="flex w-full items-start justify-between gap-2">
        <span
          className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-xl transition-colors ${
            featured
              ? 'bg-primary text-primary-content'
              : 'bg-base-300/80 text-base-content/75 group-hover:text-base-content'
          }`}
        >
          {icon}
        </span>
        {badgeCount > 0 && (
          <span
            className="badge badge-sm badge-primary tabular-nums shrink-0"
            aria-label={`${badgeCount} updates`}
          >
            {badgeCount}
          </span>
        )}
      </div>

      <span className="min-w-0 space-y-1">
        <span className="block text-base font-semibold leading-snug text-base-content">
          {label}
        </span>
        <span className="block text-xs leading-relaxed text-base-content/60">{description}</span>
      </span>
    </button>
  );
}
