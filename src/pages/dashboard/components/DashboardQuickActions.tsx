import { Download, FolderOpen, Globe, Inbox } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceView } from '@/app/store';

interface DashboardQuickActionsProps {
  setWorkspaceView: (view: WorkspaceView) => void;
}

export function DashboardQuickActions({ setWorkspaceView }: DashboardQuickActionsProps) {
  const { t } = useTranslation('dashboard');

  return (
    <div className="grid grid-cols-1 gap-5 md:grid-cols-2">
      <section className="space-y-3" aria-labelledby="dashboard-manage-heading">
        <h2 id="dashboard-manage-heading" className="text-base font-semibold">
          {t('sections.manage_mods')}
        </h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <ActionTile
            label={t('actions.mods_manager')}
            description={t('actions.mods_manager_desc')}
            icon={<FolderOpen size={18} aria-hidden="true" />}
            featured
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
  featured = false,
  onClick,
}: {
  label: string;
  description: string;
  icon: ReactNode;
  featured?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-description={description}
      title={description}
      className={`group relative flex min-h-28 w-full flex-col items-center justify-center gap-2 rounded-xl border p-4 text-center transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2 ${
        featured
          ? 'border-primary/40 bg-primary/10 hover:border-primary/60 hover:bg-primary/15'
          : 'border-base-content/10 bg-base-200/70 hover:border-base-content/20 hover:bg-base-200'
      }`}
      onClick={onClick}
    >
      <span
        className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-lg ${
          featured ? 'bg-primary/15 text-primary' : 'bg-base-300/70 text-base-content/70'
        }`}
      >
        {icon}
      </span>
      <span className="block text-sm font-semibold text-base-content">{label}</span>
    </button>
  );
}
