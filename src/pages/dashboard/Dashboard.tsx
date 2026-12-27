import { useEffect, useMemo, useRef } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { useSettingsValue } from '@/entities/settings';
import { useIdleReady } from '@/shared/lib/hooks/useIdleReady';
import type { DashboardPayload } from './model/dashboard';
import { useAppStore } from '@/app/store';
import { useDashboardStats } from './hooks/useDashboardStats';
import { useActiveKeybindings } from './hooks/useActiveKeybindings';
import { getGameTypeKey, useActiveGame, type GameType } from '@/entities/game';
import { useModUpdates } from '@/entities/mod';
import { useDiagnosticsSummary } from '@/features/conflict-report';
import { DashboardActivity } from './components/DashboardActivity';
import { DashboardCharts } from './components/DashboardCharts';
import { DashboardQuickActions } from './components/DashboardQuickActions';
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
  const { settings } = useSettingsValue();
  const { data, isLoading, isError, refresh } = useDashboardStats();
  const { activeGame } = useActiveGame();
  const secondaryReady = useIdleReady(400, Boolean(activeGameId) && !isLoading);
  const tier1MarkedRef = useRef(false);

  useEffect(() => {
    if (!tier1MarkedRef.current && data && typeof performance !== 'undefined') {
      tier1MarkedRef.current = true;
      performance.mark('emmm:dashboard_tier1');
    }
  }, [data]);

  const keyviewerRuntime = useQuery({
    queryKey: ['keyviewerRuntimeDiagnostics', activeGameId, settings?.revision],
    queryFn: () => commands.getKeyviewerRuntimeDiagnostics(activeGameId!),
    enabled: Boolean(activeGameId) && secondaryReady,
    staleTime: 10_000,
  });
  const safeModeActive = Boolean(
    activeGameId && settings?.safety?.runtime_safe_mode_by_game?.[activeGameId],
  );
  const { data: modUpdates = [] } = useModUpdates(secondaryReady ? (activeGameId ?? null) : null);
  const availableUpdatesCount = useMemo(
    () =>
      modUpdates.filter((item) => item.status === 'available' && !(safeModeActive && !item.is_safe))
        .length,
    [modUpdates, safeModeActive],
  );
  const storageEstimateStatus = useStorageEstimate(
    activeGame?.id ?? null,
    activeGame?.mod_path,
    data?.duplicate_waste_bytes ?? 0,
  );
  const diagnosticsSummary = useDiagnosticsSummary(activeGame?.id ?? null, {
    autoFetchRuntime: secondaryReady,
    autoFetchConflicts: secondaryReady,
  });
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
        </div>

        <div className="dashboard-entrance__content">
          <DashboardStats
            stats={stats}
            selectedGameLabel={selectedGameLabel}
            selectedGameModCount={activeGame ? stats.total_mods : null}
            diagnosticsAttention={
              activeGameId && secondaryReady && !diagnosticsSummary.activeConflicts.isLoading
                ? diagnosticsSummary.totalAttention
                : null
            }
            diagnosticsLoading={Boolean(
              activeGameId && (!secondaryReady || diagnosticsSummary.activeConflicts.isLoading),
            )}
            duplicateWasteBytes={duplicateWasteBytes}
            storageEstimateStatus={storageEstimateStatus}
            onOpenCollections={() => setWorkspaceView('collections')}
            onOpenStorageOptimizer={() => setWorkspaceView('storage-optimizer')}
            onOpenDiagnostics={activeGameId ? () => setWorkspaceView('diagnostics') : undefined}
          />
        </div>

        <div className="dashboard-entrance__actions">
          <DashboardQuickActions
            setWorkspaceView={setWorkspaceView}
            availableUpdatesCount={availableUpdatesCount}
          />
        </div>

        <div className="dashboard-entrance__content space-y-6">
          <DashboardIdentitySuggestions
            gameId={secondaryReady ? activeGameId : null}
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
            keyviewerRuntime={keyviewerRuntime.data}
            recentMods={recentMods}
            objectModCounts={data.object_mod_counts}
          />
        </div>
      </div>
    </div>
  );
}
