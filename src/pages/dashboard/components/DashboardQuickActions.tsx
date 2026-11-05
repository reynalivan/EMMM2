import { ArrowUpRight, Download, FolderOpen, Globe, Inbox } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceView } from '@/app/store';

interface DashboardQuickActionsProps {
  setWorkspaceView: (view: WorkspaceView) => void;
}

export function DashboardQuickActions({ setWorkspaceView }: DashboardQuickActionsProps) {
  const { t } = useTranslation('dashboard');

  return (
    <div className="space-y-5">
      <section className="space-y-3" aria-labelledby="dashboard-manage-heading">
        <h2 id="dashboard-manage-heading" className="text-base font-semibold">
          {t('sections.manage_mods')}
        </h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <ActionTile
            label={t('actions.mods_manager')}
            description={t('actions.mods_manager_desc')}
            icon={<FolderOpen size={18} aria-hidden="true" />}
            onClick={() => setWorkspaceView('mods')}
          />
          <ActionTile
            label={t('actions.mod_inbox')}
            description={t('actions.mod_inbox_desc')}
            icon={<Inbox size={18} aria-hidden="true" />}
            onClick={() => setWorkspaceView('mod-inbox')}
          />
        </div>
      </section>

      <section className="space-y-3" aria-labelledby="dashboard-discover-heading">
        <h2 id="dashboard-discover-heading" className="text-base font-semibold">
          {t('sections.discover')}
        </h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <ActionTile
            label={t('actions.discover')}
            description={t('actions.discover_desc')}
            icon={<Globe size={18} aria-hidden="true" />}
            onClick={() => setWorkspaceView('browser')}
          />
          <ActionTile
            label={t('actions.downloads')}
            description={t('actions.downloads_desc')}
            icon={<Download size={18} aria-hidden="true" />}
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
  onClick,
}: {
  label: string;
  description: string;
  icon: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="group flex min-h-24 w-full items-center gap-4 rounded-xl border border-base-content/10 bg-base-200/70 p-4 text-left transition-colors hover:border-base-content/20 hover:bg-base-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2"
      onClick={onClick}
    >
      <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg bg-base-300/70 text-base-content/70 transition-colors group-hover:text-primary">
        {icon}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block text-sm font-semibold text-base-content">{label}</span>
        <span className="mt-1 block truncate text-xs text-base-content/55">{description}</span>
      </span>
      <ArrowUpRight
        size={16}
        className="shrink-0 text-base-content/40 transition-colors group-hover:text-base-content/70"
        aria-hidden="true"
      />
    </button>
  );
}
