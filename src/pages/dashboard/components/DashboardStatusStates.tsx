import { Gamepad2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useInRouterContext, useNavigate } from 'react-router-dom';
import { useAppStore } from '@/app/store';

export function DashboardLoadingState() {
  const { t } = useTranslation(['dashboard']);
  return (
    <div
      className="workspace-context-enter workspace-scroll-owner h-full overflow-y-auto bg-base-100"
      role="status"
      aria-busy="true"
      aria-label={t('dashboard:loading', 'Loading dashboard')}
    >
      <div className="mx-auto max-w-7xl space-y-6 p-6 pt-[calc(var(--workspace-topbar-height)+1.5rem)]">
        <div className="flex items-center justify-between gap-4">
          <div className="skeleton h-8 w-44 rounded-lg" />
        </div>

        <div className="rounded-2xl border border-base-content/10 bg-base-200/40 p-3">
          <div className="grid gap-3 xl:grid-cols-[minmax(11rem,0.8fr)_3fr] xl:items-stretch">
            <div className="flex items-center gap-3 rounded-lg bg-base-100/50 px-3 py-2.5">
              <div className="skeleton h-10 w-10 shrink-0 rounded-lg" />
              <div className="min-w-0 flex-1 space-y-2">
                <div className="skeleton h-3.5 w-24 rounded" />
                <div className="skeleton h-6 w-16 rounded" />
              </div>
            </div>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              {[0, 1, 2].map((index) => (
                <div
                  key={index}
                  className="rounded-lg border border-base-content/10 bg-base-100/65 p-2.5 space-y-2"
                >
                  <div className="skeleton h-3.5 w-24 rounded" />
                  <div className="skeleton h-6 w-20 rounded" />
                </div>
              ))}
            </div>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
          {[0, 1, 2, 3].map((index) => (
            <div key={index} className="skeleton h-11 rounded-xl border border-base-content/5" />
          ))}
        </div>

        <div className="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)] lg:gap-6">
          <div className="rounded-xl border border-base-content/8 bg-base-200/70 p-6 space-y-4">
            <div className="skeleton h-4 w-40 rounded" />
            <div className="flex items-center gap-6">
              <div className="skeleton h-36 w-36 shrink-0 rounded-full" />
              <div className="flex-1 space-y-2.5">
                <div className="skeleton h-3.5 w-3/4 rounded" />
                <div className="skeleton h-3.5 w-2/3 rounded" />
                <div className="skeleton h-3.5 w-1/2 rounded" />
              </div>
            </div>
          </div>
          <div className="rounded-xl border border-base-content/8 bg-base-200/70 p-6 space-y-4">
            <div className="skeleton h-4 w-32 rounded" />
            <div className="skeleton h-3 w-full rounded-full" />
            <div className="grid grid-cols-2 gap-3 pt-2">
              {[0, 1, 2, 3].map((index) => (
                <div key={index} className="skeleton h-14 rounded-lg" />
              ))}
            </div>
          </div>
        </div>

        <div className="grid grid-cols-1 gap-4 xl:grid-cols-2 xl:gap-6">
          {[0, 1].map((cardIndex) => (
            <div
              key={cardIndex}
              className="rounded-xl border border-base-content/10 bg-base-200/60 p-5 sm:p-6 space-y-3"
            >
              <div className="skeleton h-4 w-36 rounded" />
              {[0, 1, 2, 3].map((rowIndex) => (
                <div key={rowIndex} className="flex items-center gap-3 py-1">
                  <div className="skeleton h-10 w-10 shrink-0 rounded-lg" />
                  <div className="flex-1 space-y-1.5">
                    <div className="skeleton h-3.5 w-2/3 rounded" />
                    <div className="skeleton h-3 w-1/3 rounded" />
                  </div>
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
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

function WelcomeRouteButton({
  className,
  children,
}: {
  className: string;
  children: React.ReactNode;
}) {
  const navigate = useNavigate();
  return (
    <button type="button" onClick={() => navigate('/welcome')} className={className}>
      {children}
    </button>
  );
}

export function DashboardEmptyState() {
  const { t } = useTranslation(['dashboard']);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const inRouter = useInRouterContext();

  return (
    <div className="workspace-context-enter flex h-full flex-col items-center justify-center bg-base-100 pt-[var(--workspace-topbar-height)]">
      <div className="max-w-md px-6 text-center">
        <Gamepad2 size={24} className="mx-auto mb-4 text-base-content/55" />
        <h1 className="mb-2 text-xl font-medium text-base-content">{t('empty.title')}</h1>
        <p className="mb-6 text-sm text-base-content/70">{t('empty.subtitle')}</p>
        {inRouter ? (
          <WelcomeRouteButton className="btn btn-primary gap-2">
            <Gamepad2 size={16} />
            {t('empty.add_game')}
          </WelcomeRouteButton>
        ) : (
          <button onClick={() => setWorkspaceView('settings')} className="btn btn-primary gap-2">
            <Gamepad2 size={16} />
            {t('empty.add_game')}
          </button>
        )}
      </div>
    </div>
  );
}
