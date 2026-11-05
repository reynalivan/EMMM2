import { Gamepad2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';

export function DashboardLoadingState() {
  return (
    <div className="workspace-context-enter flex h-full items-center justify-center bg-base-100 pt-[var(--workspace-topbar-height)]">
      <span className="loading loading-spinner loading-lg text-primary"></span>
    </div>
  );
}

export function DashboardErrorState({ onRetry }: { onRetry: () => void }) {
  const { t } = useTranslation(['dashboard']);

  return (
    <div className="workspace-context-enter flex h-full items-center justify-center bg-base-100 pt-[var(--workspace-topbar-height)]">
      <div className="alert alert-error max-w-md">
        <div>
          <h3 className="font-bold">{t('error.message')}</h3>
          <button className="btn btn-sm btn-outline mt-3" onClick={onRetry}>
            {t('error.retry')}
          </button>
        </div>
      </div>
    </div>
  );
}

export function DashboardEmptyState() {
  const { t } = useTranslation(['dashboard']);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);

  return (
    <div className="workspace-context-enter flex h-full flex-col items-center justify-center bg-base-100 pt-[var(--workspace-topbar-height)]">
      <div className="max-w-md px-6 text-center">
        <Gamepad2 size={24} className="mx-auto mb-4 text-base-content/55" />
        <h1 className="mb-2 text-xl font-medium text-base-content">{t('empty.title')}</h1>
        <p className="mb-6 text-sm text-base-content/70">{t('empty.subtitle')}</p>
        <button onClick={() => setWorkspaceView('settings')} className="btn btn-primary gap-2">
          <Gamepad2 size={16} />
          {t('empty.add_game')}
        </button>
      </div>
    </div>
  );
}
