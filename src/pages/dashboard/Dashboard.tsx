import { Settings } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DashboardPayload } from './model/dashboard';
import { useAppStore } from '@/app/store';
import { useDashboardStats } from './hooks/useDashboardStats';
import { useActiveKeybindings } from './hooks/useActiveKeybindings';
import { getGameTypeKey, useActiveGame, type GameType } from '@/entities/game';
import { useActiveConflicts } from '@/features/mod-runtime';
import { DashboardActivity } from './components/DashboardActivity';
import { DashboardCharts } from './components/DashboardCharts';
import { DashboardQuickActions } from './components/DashboardQuickActions';
import { DashboardQuickPlay } from './components/DashboardQuickPlay';
import { DashboardStats } from './components/DashboardStats';
import { DashboardIdentitySuggestions } from './components/DashboardIdentitySuggestions';
import { useStorageEstimate } from './hooks/useStorageEstimate';
import {
  DashboardEmptyState,
  DashboardErrorState,
  DashboardLoadingState,
} from './components/DashboardStatusStates';

export default function Dashboard() {
  const { t } = useTranslation(['dashboard', 'common']);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const { data, isLoading, isError, refresh } = useDashboardStats();
  const { activeGame } = useActiveGame();
  const storageEstimateStatus = useStorageEstimate(activeGame?.id ?? null, activeGame?.mod_path);
  const activeConflicts = useActiveConflicts();
  const folderConflictCount = useAppStore((state) =>
    activeGame?.id
      ? (state.folderConflictReportsByGame[activeGame.id]?.groups.length ??
        state.folderConflictsByGame[activeGame.id]?.length ??
        0)
      : 0,
  );
  const {
    keybindings,
    isLoading: keybindingsLoading,
    isError: keybindingsError,
  } = useActiveKeybindings();

  if (isLoading) {
    return <DashboardLoadingState />;
  }

  if (isError || !data) {
    return <DashboardErrorState onRetry={refresh} />;
  }

  if (data.stats.total_games === 0) {
    return <DashboardEmptyState />;
  }

  const { stats } = data;
  const duplicateWasteBytes = data.duplicate_waste_bytes;
  const categoryDistribution = data.category_distribution;
  const selectedGameLabel = activeGame ? getGameTypeKey(activeGame.game_type as GameType) : null;
  const recentMods: DashboardPayload['recent_mods'] = data.recent_mods;

  return (
    <div className="workspace-scroll-owner h-full overflow-y-auto bg-base-100">
      <div className="dashboard-entrance max-w-7xl mx-auto space-y-6 p-6 pt-[calc(var(--workspace-topbar-height)+1.5rem)]">
        <div className="dashboard-entrance__scope flex items-center justify-between gap-4">
          <div className="min-w-0">
            <h1 className="text-2xl font-medium">{t('header.title')}</h1>
          </div>
          <div className="flex shrink-0 items-center gap-1">
            <DashboardQuickPlay
              activeGame={activeGame ?? null}
              onSetupExecutable={() => {
                setSettingsTab('games');
                setWorkspaceView('settings');
              }}
            />
            <button
              type="button"
              className="btn btn-ghost btn-sm btn-square text-base-content/65 hover:text-base-content"
              aria-label={t('actions.settings')}
              title={t('actions.settings')}
              onClick={() => setWorkspaceView('settings')}
            >
              <Settings size={17} aria-hidden="true" />
            </button>
          </div>
        </div>

        <div className="dashboard-entrance__content">
          <DashboardStats
            stats={stats}
            selectedGameLabel={selectedGameLabel}
            selectedGameModCount={activeGame ? stats.total_mods : null}
            hashConflicts={activeConflicts.data?.length ?? (activeConflicts.isLoading ? null : 0)}
            folderConflicts={folderConflictCount}
            duplicateWasteBytes={duplicateWasteBytes}
            storageEstimateStatus={storageEstimateStatus}
            onOpenCollections={() => setWorkspaceView('collections')}
            onOpenStorageOptimizer={() => setWorkspaceView('storage-optimizer')}
            onOpenHashConflicts={activeGameId ? () => setWorkspaceView('mod-conflicts') : undefined}
            onOpenFolderConflicts={
              activeGameId ? () => setWorkspaceView('folder-conflicts') : undefined
            }
          />
        </div>

        <div className="dashboard-entrance__actions">
          <DashboardQuickActions setWorkspaceView={setWorkspaceView} />
        </div>

        <div className="dashboard-entrance__content space-y-6">
          <DashboardIdentitySuggestions
            gameId={activeGameId}
            onOpenSettings={() => {
              setSettingsTab('catalog');
              setWorkspaceView('settings');
            }}
          />

          <DashboardCharts stats={stats} categoryDistribution={categoryDistribution} />
          <DashboardActivity
            activeGame={activeGame}
            keybindings={keybindings}
            keybindingsLoading={keybindingsLoading}
            keybindingsError={keybindingsError}
            recentMods={recentMods}
            objectModCounts={data.object_mod_counts}
          />
        </div>
      </div>
    </div>
  );
}
