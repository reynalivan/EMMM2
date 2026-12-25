import { beforeEach, describe, expect, it, vi } from 'vitest';
import { waitFor } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { QueryObserver } from '@tanstack/react-query';
import { useToastStore } from '@/shared/ui/toast';
import { queryClient } from '@/shared/lib/queryClient';
import { settingsKeys } from '@/entities/settings';
import type { CollectionRuntimeDescriptor, CollectionSummary } from '@/entities/collection';
import type {
  DiskReconcileResult,
  FolderNameConflictGroup,
  GameActivationResult,
  AppSettings,
} from '@/shared/api/tauri/bindings';
import { useAppStore } from './useAppStore';

const folderConflict: FolderNameConflictGroup = {
  group_id: 'alice-blue',
  identity: 'alice/blue',
  display_name: 'Blue',
  candidates: [
    { path: 'C:/Mods/Alice/Blue', folder_name: 'Blue', base_name: 'Blue', is_enabled: true },
    {
      path: 'C:/Mods/Alice/DISABLED Blue',
      folder_name: 'DISABLED Blue',
      base_name: 'Blue',
      is_enabled: false,
    },
  ],
};

function diskReconcileResult(overrides: Partial<DiskReconcileResult> = {}): DiskReconcileResult {
  return {
    game_id: 'g1',
    reconcile_revision: 1,
    reason: 'WatcherBatch',
    status: 'Applied',
    scan_scope: 'Scoped',
    folder_conflicts: [],
    rename_confirmations: [],
    error_message: null,
    changed_roots: [],
    objects_changed: false,
    folders_changed: false,
    collections_changed: false,
    runtime_file_changed: false,
    thumbnail_roots: [],
    cleared_selection_paths: [],
    path_updates: [],
    collection_reference_impact: {
      affected_collection_count: 0,
      affected_collection_names: [],
      rewritten_paths: [],
      missing_paths: [],
    },
    change_summary: {
      object_changes: { added: 0, removed: 0, renamed: 0, modified: 0 },
      mod_changes: { added: 0, removed: 0, renamed: 0, modified: 0 },
      object_sample_names: [],
      mod_sample_names: [],
      has_user_visible_changes: false,
    },
    pending_runtime_effects: { collections_dirty: false, overlay_refresh: false },
    warnings: [],
    ...overrides,
  };
}

// Snapshot the pristine state (defaults + actions) once, restore before each test.
const initialState = useAppStore.getState();

function settingsSnapshot(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    revision: 0,
    theme: 'onyx',
    language: 'en',
    games: [],
    active_game_id: null,
    safety: { keywords: [] },
    ai: { enabled: false, base_url: null, has_api_key: false },
    auto_close_launcher: false,
    ...overrides,
  };
}

function collectionPrefetchReply(
  command: string,
): CollectionRuntimeDescriptor | CollectionSummary[] | undefined {
  if (command === 'list_collections') return [];
  if (command !== 'get_collection_runtime_descriptor') return undefined;
  return {
    game_id: 'genshin',
    active_collection_id: null,
    active_collection_name: null,
    runtime_status: 'clean',
    missing_count: 0,
    safety: { is_safe: true, is_safety_classified: true },
    counts: { active_mod_count: 0, object_count: 0, enabled_object_count: 0 },
    last_changes: null,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation((command) =>
    Promise.resolve(collectionPrefetchReply(command)),
  );
  queryClient.clear();
  useAppStore.setState(initialState, true);
  useToastStore.setState({ toasts: [] });
});

describe('useAppStore smoke net', () => {
  describe('startup recovery', () => {
    it('refreshes cold reads exactly once after the current startup baseline is ready', async () => {
      let releaseOld!: (value: string) => void;
      const oldRead = new Promise<string>((resolve) => {
        releaseOld = resolve;
      });
      const read = vi
        .fn<() => Promise<string>>()
        .mockImplementationOnce(() => oldRead)
        .mockResolvedValue('current-baseline');
      const observer = new QueryObserver(queryClient, {
        queryKey: ['dashboard-stats', 'genshin'],
        queryFn: read,
      });
      const unsubscribe = observer.subscribe(() => undefined);
      const settings = settingsSnapshot({ active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game')
          return Promise.resolve({ game_id: 'genshin', generation: 7, phase: 'syncing', settings });
        return Promise.resolve(null);
      });
      try {
        await useAppStore.getState().initStore();
        await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
        const status = {
          game_id: 'genshin',
          generation: 7,
          phase: 'ready' as const,
          reconcile_revision: 21,
          runtime_sync_generation: null,
          error: null,
        };
        useAppStore.getState().setGameActivationStatus(status);
        await waitFor(() =>
          expect(queryClient.getQueryData(['dashboard-stats', 'genshin'])).toBe('current-baseline'),
        );
        expect(useAppStore.getState().startupRecoveryGameId).toBeNull();
        useAppStore.getState().setGameActivationStatus(status);
        releaseOld('late-stale-value');
        await oldRead;
        expect(read).toHaveBeenCalledTimes(2);
        expect(queryClient.getQueryData(['dashboard-stats', 'genshin'])).toBe('current-baseline');
      } finally {
        unsubscribe();
      }
    });

    it('hydrates settings and provisional selection without waiting for startup activation', async () => {
      let finishActivation!: (activation: GameActivationResult) => void;
      const activation = new Promise<GameActivationResult>((resolve) => {
        finishActivation = resolve;
      });
      const settings = settingsSnapshot({ revision: 50, active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game') return activation;
        return Promise.resolve(null);
      });
      let hydrated = false;
      const initialization = useAppStore
        .getState()
        .initStore()
        .then(() => {
          hydrated = true;
        });
      try {
        await waitFor(() => expect(hydrated).toBe(true));
        expect(queryClient.getQueryData(settingsKeys.all)).toEqual(settings);
        expect(useAppStore.getState().activeGameId).toBeNull();
        expect(useAppStore.getState().requestedGameId).toBe('genshin');
        expect(useAppStore.getState().startupRecoveryGameId).toBe('genshin');
        await useAppStore.getState().initStore();
        expect(
          vi.mocked(invoke).mock.calls.filter(([command]) => command === 'set_active_game'),
        ).toHaveLength(1);
      } finally {
        finishActivation({ game_id: 'genshin', generation: 8, phase: 'syncing', settings });
        await initialization;
        await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
        expect(useAppStore.getState().startupRecoveryGameId).toBe('genshin');
      }
    });

    it('does not let a delayed startup receipt replace a newer explicit selection', async () => {
      let finishActivation!: (activation: GameActivationResult) => void;
      const activation = new Promise<GameActivationResult>((resolve) => {
        finishActivation = resolve;
      });
      const settings = settingsSnapshot({ revision: 50, active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command, args) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game') {
          if ((args as { gameId: string }).gameId === 'genshin') return activation;
          return Promise.resolve({
            game_id: 'new-game',
            generation: 9,
            phase: 'syncing',
            settings: settingsSnapshot({ revision: 51, active_game_id: 'new-game' }),
          });
        }
        return Promise.resolve(null);
      });
      let hydrated = false;
      const initialization = useAppStore
        .getState()
        .initStore()
        .then(() => {
          hydrated = true;
        });
      try {
        await waitFor(() => expect(hydrated).toBe(true));
        await useAppStore.getState().setActiveGameId('new-game', { deferWorkspacePrefetch: true });
        expect(useAppStore.getState().startupRecoveryGameId).toBeNull();
      } finally {
        finishActivation({ game_id: 'genshin', generation: 8, phase: 'syncing', settings });
        await initialization;
      }
      expect(useAppStore.getState().activeGameId).toBe('new-game');
      expect(queryClient.getQueryData<AppSettings>(settingsKeys.all)?.revision).toBe(51);
    });

    it('preserves an early ready event over its delayed syncing receipt', async () => {
      let finishActivation!: (activation: GameActivationResult) => void;
      const activation = new Promise<GameActivationResult>((resolve) => {
        finishActivation = resolve;
      });
      const settings = settingsSnapshot({ active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game') return activation;
        return Promise.resolve(null);
      });
      const initialization = useAppStore.getState().initStore();
      await waitFor(() =>
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('set_active_game', { gameId: 'genshin' }),
      );
      useAppStore.getState().setGameActivationStatus({
        game_id: 'genshin',
        generation: 8,
        phase: 'ready',
        reconcile_revision: 20,
        runtime_sync_generation: null,
        error: null,
      });
      finishActivation({ game_id: 'genshin', generation: 8, phase: 'syncing', settings });
      await initialization;
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
      expect(useAppStore.getState().gameActivationByGame.genshin.phase).toBe('ready');
    });

    it('surfaces a failed background activation and retries without a dangling startup request', async () => {
      const settings = settingsSnapshot({ active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game')
          return Promise.reject(new Error('activation unavailable'));
        return Promise.resolve(null);
      });
      await useAppStore.getState().initStore();
      await waitFor(() =>
        expect(useAppStore.getState().gameActivationByGame.genshin?.phase).toBe('failed'),
      );
      expect(useAppStore.getState().activeGameId).toBeNull();
      const toasts = useToastStore.getState().toasts;
      expect(toasts[toasts.length - 1]?.message).toContain('activation unavailable');
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game')
          return Promise.resolve({ game_id: 'genshin', generation: 9, phase: 'syncing', settings });
        return Promise.resolve(null);
      });
      await useAppStore.getState().initStore();
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
      expect(useAppStore.getState().requestedGameId).toBeNull();
    });

    it('shares overlapping startup reads and activation until initialization settles', async () => {
      let finishSettings!: (settings: AppSettings) => void;
      const pendingSettings = new Promise<AppSettings>((resolve) => {
        finishSettings = resolve;
      });
      let finishActivation!: (activation: GameActivationResult) => void;
      const pendingActivation = new Promise<GameActivationResult>((resolve) => {
        finishActivation = resolve;
      });
      const settings = settingsSnapshot({ active_game_id: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return pendingSettings;
        if (command === 'set_active_game') return pendingActivation;
        return Promise.resolve(null);
      });

      const first = useAppStore.getState().initStore();
      const second = useAppStore.getState().initStore();
      await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('get_settings'));
      finishSettings(settings);
      await waitFor(() =>
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('set_active_game', { gameId: 'genshin' }),
      );
      const third = useAppStore.getState().initStore();
      finishActivation({
        game_id: 'genshin',
        generation: 1,
        phase: 'syncing',
        settings,
      });
      await Promise.all([first, second, third]);

      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(1);
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'set_active_game'),
      ).toHaveLength(1);
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
    });

    it('allows a later initialization after a failed startup read', async () => {
      vi.mocked(invoke).mockRejectedValueOnce(new Error('settings temporarily unavailable'));
      await expect(useAppStore.getState().initStore()).rejects.toThrow(
        'settings temporarily unavailable',
      );
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settingsSnapshot());
        throw new Error(`Unexpected command: ${command}`);
      });

      await useAppStore.getState().initStore();

      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(2);
    });

    it('captures source-unavailable recovery before publishing the active game', async () => {
      const settings = settingsSnapshot({ active_game_id: 'genshin' });
      vi.mocked(listen).mockImplementation(async (event, handler) => {
        if (event === 'disk_reconcile:result') {
          handler({
            payload: diskReconcileResult({
              game_id: 'genshin',
              reconcile_revision: 1,
              status: 'SourceUnavailable',
              error_message: 'Mods drive is unavailable',
              folder_conflicts: [],
              rename_confirmations: [],
            }),
          } as never);
        }
        return () => undefined;
      });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game')
          return Promise.resolve({
            game_id: 'genshin',
            generation: 1,
            phase: 'source_unavailable',
            settings,
          });
        return Promise.resolve(null);
      });

      await useAppStore.getState().initStore();
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));

      const state = useAppStore.getState();
      expect(state.activeGameId).toBe('genshin');
      expect(state.diskReconcileByGame.genshin?.unavailable).toBe('Mods drive is unavailable');
    });

    it('shows a visible toast when startup recovery fails', async () => {
      vi.mocked(invoke).mockRejectedValueOnce(new Error('startup disk scan failed'));

      await expect(useAppStore.getState().initStore()).rejects.toThrow('startup disk scan failed');

      const toasts = useToastStore.getState().toasts;
      expect(toasts[toasts.length - 1]?.message).toContain('startup disk scan failed');
    });

    it('does not restart recovery for an onboarding game already made active', async () => {
      useAppStore.setState({ activeGameId: 'genshin' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') {
          return Promise.resolve({ active_game_id: 'genshin', auto_close_launcher: false });
        }
        if (command === 'get_collection_runtime_descriptor' || command === 'list_collections') {
          return Promise.resolve(null);
        }
        return Promise.reject(new Error(`Unexpected command: ${command}`));
      });

      await useAppStore.getState().initStore();

      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('set_active_game', 'genshin');
    });

    it('falls back to the first configured game when startup active_game_id is null', async () => {
      const settings = settingsSnapshot({
        active_game_id: null,
        games: [
          {
            id: 'hsr',
            name: 'Star Rail',
            game_type: 1,
            mod_path: 'C:/Mods/HSR',
            game_exe: null,
            loader_exe: null,
            launch_args: null,
          },
          {
            id: 'genshin',
            name: 'Genshin',
            game_type: 0,
            mod_path: 'C:/Mods/Genshin',
            game_exe: null,
            loader_exe: null,
            launch_args: null,
          },
        ],
      });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'hsr',
            generation: 1,
            phase: 'syncing',
            settings: { ...settings, active_game_id: 'hsr' },
          });
        }
        return Promise.resolve(null);
      });

      await useAppStore.getState().initStore();
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('hsr'));
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('set_active_game', { gameId: 'hsr' });
    });

    it('falls back to the first configured game when startup active_game_id is stale', async () => {
      const settings = settingsSnapshot({
        active_game_id: 'deleted-game',
        games: [
          {
            id: 'zzz',
            name: 'Zenless',
            game_type: 2,
            mod_path: 'C:/Mods/ZZZ',
            game_exe: null,
            loader_exe: null,
            launch_args: null,
          },
        ],
      });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'zzz',
            generation: 1,
            phase: 'syncing',
            settings: { ...settings, active_game_id: 'zzz' },
          });
        }
        return Promise.resolve(null);
      });

      await useAppStore.getState().initStore();
      await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('zzz'));
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('set_active_game', { gameId: 'zzz' });
    });

    it('keeps activeGameId null when no games are configured', async () => {
      const settings = settingsSnapshot({ active_game_id: null, games: [] });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(settings);
        return Promise.resolve(null);
      });

      await useAppStore.getState().initStore();

      expect(useAppStore.getState().activeGameId).toBeNull();
      expect(useAppStore.getState().requestedGameId).toBeNull();
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'set_active_game'),
      ).toHaveLength(0);
    });
    it('does not restore a stale startup game after a newer selection', async () => {
      let releaseSettings!: (settings: {
        active_game_id: string;
        auto_close_launcher: boolean;
      }) => void;
      const pendingSettings = new Promise<{ active_game_id: string; auto_close_launcher: boolean }>(
        (resolve) => {
          releaseSettings = resolve;
        },
      );
      vi.mocked(invoke).mockImplementation((command, args) => {
        if (command === 'get_settings') return pendingSettings;
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: (args as { gameId: string }).gameId,
            generation: 1,
            phase: 'syncing',
          });
        }
        return Promise.reject(new Error(`Unexpected command: ${command}`));
      });

      const initializing = useAppStore.getState().initStore();
      await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('get_settings'));
      await useAppStore.getState().setActiveGameId('game-c', { deferWorkspacePrefetch: true });
      releaseSettings({ active_game_id: 'game-a', auto_close_launcher: false });
      await initializing;

      expect(useAppStore.getState().activeGameId).toBe('game-c');
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'set_active_game'),
      ).toEqual([['set_active_game', { gameId: 'game-c' }]]);
    });

    it('applies a newer recovery event received while startup queries are pending', async () => {
      let emitReconcile!: (event: { payload: DiskReconcileResult }) => void;
      let releasePrefetch!: () => void;
      const unlisten = vi.fn();
      const pendingPrefetch = new Promise<void>((resolve) => {
        releasePrefetch = resolve;
      });
      vi.mocked(listen).mockImplementation(async (event, handler) => {
        if (event === 'disk_reconcile:result') {
          emitReconcile = handler as unknown as (event: { payload: DiskReconcileResult }) => void;
        }
        return unlisten;
      });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') {
          emitReconcile({
            payload: diskReconcileResult({
              game_id: 'genshin',
              reconcile_revision: 1,
              status: 'AppliedWithFolderConflicts',
              folder_conflicts: [folderConflict],
            }),
          });
          return Promise.resolve({ active_game_id: 'genshin', auto_close_launcher: false });
        }
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'genshin',
            generation: 1,
            phase: 'syncing',
            settings: settingsSnapshot({ active_game_id: 'genshin' }),
          });
        }
        return pendingPrefetch.then(() => collectionPrefetchReply(command));
      });

      const initializing = useAppStore.getState().initStore();
      let initializationCompleted = false;
      void initializing.then(() => {
        initializationCompleted = true;
      });
      try {
        await waitFor(() => expect(useAppStore.getState().activeGameId).toBe('genshin'));
        await waitFor(() => expect(initializationCompleted).toBe(true));
        expect(unlisten).not.toHaveBeenCalled();
        emitReconcile({
          payload: diskReconcileResult({ game_id: 'genshin', reconcile_revision: 2 }),
        });
        emitReconcile({
          payload: diskReconcileResult({ game_id: 'another-game', reconcile_revision: 1 }),
        });

        expect(useAppStore.getState().folderConflictReportsByGame.genshin?.revision).toBe(1);
        expect(useAppStore.getState().takeStartupDiskReconcileResults('genshin')).toMatchObject([
          { reconcile_revision: 2, game_id: 'genshin' },
        ]);
        expect(
          useAppStore.getState().takeStartupDiskReconcileResults('another-game'),
        ).toMatchObject([{ reconcile_revision: 1, game_id: 'another-game' }]);
        expect(unlisten).toHaveBeenCalledOnce();
      } finally {
        releasePrefetch();
        await initializing;
        vi.mocked(invoke).mockReset();
      }
    });
  });

  describe('initial state', () => {
    it('has the expected defaults per domain', () => {
      const s = useAppStore.getState();
      expect(s.activeGameId).toBeNull();
      expect(s.workspaceView).toBe('dashboard');
      expect(s.isAppMenuOpen).toBe(false);
      expect(s.currentPath).toEqual([]);
      expect(s.mobileActivePane).toBe('sidebar');
      expect(s.isPreviewOpen).toBe(true);
      expect(s.gridSelection.size).toBe(0);
      expect(s.selectedModPath).toBeNull();
      expect(s.workspacePreviewTransition).toEqual({ kind: 'idle', pendingTarget: null });
      expect(s.workspaceDialogState).toEqual({ kind: 'none' });
      expect(s.leftPanelWidth).toBe(260);
      expect(s.rightPanelWidth).toBe(320);
      expect(s.activePane).toBe('objectList');
      expect(s.safetyFilter).toBe('all');
    });
  });

  describe('navigation / routing', () => {
    it('switches workspace view and path', () => {
      useAppStore.getState().setAppMenuOpen(true);
      useAppStore.getState().setWorkspaceView('collections');
      useAppStore.getState().setCurrentPath(['Mods', 'Diluc']);
      expect(useAppStore.getState().workspaceView).toBe('collections');
      expect(useAppStore.getState().isAppMenuOpen).toBe(false);
      expect(useAppStore.getState().currentPath).toEqual(['Mods', 'Diluc']);
    });

    it('supports Mod Inbox as a workspace view', () => {
      useAppStore.getState().setWorkspaceView('mod-inbox');

      expect(useAppStore.getState().workspaceView).toBe('mod-inbox');
    });

    it('tracks and clears browserReturnContext when opening browser from Discover', () => {
      useAppStore.getState().openBrowserWithReturn({
        view: 'discover',
        reason: 'gb-auth',
        tabId: 'gb-auth-1',
      });
      expect(useAppStore.getState().workspaceView).toBe('browser');
      expect(useAppStore.getState().browserReturnContext).toEqual({
        view: 'discover',
        reason: 'gb-auth',
        tabId: 'gb-auth-1',
      });

      useAppStore.getState().returnFromBrowser();
      expect(useAppStore.getState().workspaceView).toBe('discover');
      expect(useAppStore.getState().browserReturnContext).toBeNull();

      useAppStore.getState().openBrowserWithReturn({
        view: 'discover',
        reason: 'mod-page',
        tabId: 'browser-tab-2',
      });
      useAppStore.getState().setWorkspaceView('mods');
      expect(useAppStore.getState().browserReturnContext).toBeNull();
    });

    it('selecting an object folder auto-navigates mobile pane to grid, deselecting back to sidebar', () => {
      useAppStore.getState().setSelectedObjectFolderPath('C:/mods/Diluc');
      expect(useAppStore.getState().selectedObjectFolderPath).toBe('C:/mods/Diluc');
      expect(useAppStore.getState().mobileActivePane).toBe('grid');

      useAppStore.getState().setSelectedObjectFolderPath(null);
      expect(useAppStore.getState().mobileActivePane).toBe('sidebar');
    });
  });

  describe('grid selection', () => {
    it('single toggle selects, sets selectedModPath, and jumps mobile pane to details', () => {
      useAppStore.getState().toggleGridSelection('mod-a');
      const s = useAppStore.getState();
      expect(s.gridSelection.has('mod-a')).toBe(true);
      expect(s.selectedModPath).toBe('mod-a');
      expect(s.mobileActivePane).toBe('details');
    });

    it('single toggle on the already-selected id keeps it selected (current behavior, no deselect)', () => {
      useAppStore.getState().toggleGridSelection('mod-a');
      useAppStore.getState().toggleGridSelection('mod-a');
      expect(useAppStore.getState().gridSelection.has('mod-a')).toBe(true);
      expect(useAppStore.getState().selectedModPath).toBe('mod-a');
    });

    it('multi toggle adds and removes without touching mobile pane', () => {
      useAppStore.getState().toggleGridSelection('mod-a', true);
      useAppStore.getState().toggleGridSelection('mod-b', true);
      expect(useAppStore.getState().gridSelection.size).toBe(2);
      expect(useAppStore.getState().mobileActivePane).toBe('sidebar');

      useAppStore.getState().toggleGridSelection('mod-b', true);
      expect(useAppStore.getState().gridSelection.has('mod-b')).toBe(false);
      expect(useAppStore.getState().selectedModPath).toBe('mod-b');
    });

    it('setGridSelection uses the last entry as selectedModPath', () => {
      useAppStore.getState().setGridSelection(new Set(['mod-a', 'mod-b']));
      expect(useAppStore.getState().selectedModPath).toBe('mod-b');
      expect(useAppStore.getState().mobileActivePane).toBe('sidebar');
    });

    it('clearGridSelection empties selection and selectedModPath', () => {
      useAppStore.getState().setGridSelection(new Set(['mod-a']));
      useAppStore.getState().clearGridSelection();
      expect(useAppStore.getState().gridSelection.size).toBe(0);
      expect(useAppStore.getState().selectedModPath).toBeNull();
    });

    it('replaceGridSelections rewrites paths in selection and selectedModPath', () => {
      useAppStore.getState().setGridSelection(new Set(['C:/mods/Old/skin', 'C:/mods/Other']));
      useAppStore
        .getState()
        .replaceGridSelections([{ oldPath: 'C:/mods/Old', newPath: 'C:/mods/New' }]);
      const s = useAppStore.getState();
      expect(s.gridSelection.has('C:/mods/New/skin')).toBe(true);
      expect(s.gridSelection.has('C:/mods/Other')).toBe(true);
      expect(s.selectedModPath).toBe('C:/mods/Other');
    });
  });

  describe('game switching', () => {
    it('publishes the authoritative settings revision returned by activation without hydration IPC', async () => {
      const before: AppSettings = {
        revision: 12,
        active_game_id: 'old-game',
        auto_close_launcher: false,
        theme: 'onyx',
        language: 'en',
        games: [],
        safety: { keywords: [] },
        ai: { enabled: false, base_url: null, has_api_key: false },
      };
      const committed = { ...before, revision: 13, active_game_id: 'genshin', theme: 'light' };
      queryClient.setQueryData(settingsKeys.all, before);
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'genshin',
            generation: 1,
            phase: 'syncing',
            settings: committed,
          });
        }
        return Promise.reject(new Error(`Unexpected command: ${command}`));
      });

      await useAppStore.getState().setActiveGameId('genshin', { deferWorkspacePrefetch: true });

      expect(queryClient.getQueryData(settingsKeys.all)).toEqual(committed);
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(0);
    });

    it('publishes post-activation settings during cold startup instead of the pre-activation cache', async () => {
      const initial: AppSettings = {
        revision: 20,
        active_game_id: 'genshin',
        auto_close_launcher: false,
        theme: 'onyx',
        language: 'en',
        games: [],
        safety: { keywords: [] },
        ai: { enabled: false, base_url: null, has_api_key: false },
      };
      const committed = { ...initial, revision: 21 };
      queryClient.setQueryData(settingsKeys.all, initial);
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'get_settings') return Promise.resolve(initial);
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'genshin',
            generation: 2,
            phase: 'syncing',
            settings: committed,
          });
        }
        return Promise.resolve(null);
      });

      await useAppStore.getState().initStore();

      expect(queryClient.getQueryData(settingsKeys.all)).toEqual(committed);
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(1);
    });

    it('propagates activation submission errors without publishing the game', async () => {
      vi.mocked(invoke).mockRejectedValueOnce(new Error('activation rejected'));

      await expect(useAppStore.getState().setActiveGameId('genshin')).rejects.toThrow(
        'activation rejected',
      );
      expect(useAppStore.getState().activeGameId).toBeNull();
      expect(useAppStore.getState().requestedGameId).toBeNull();
    });

    it('does not publish the new game before the backend resets its recovery gate', async () => {
      let releaseBackend!: () => void;
      const backendReady = new Promise<void>((resolve) => {
        releaseBackend = resolve;
      });
      vi.mocked(invoke).mockReturnValueOnce(backendReady.then(() => null));

      const switching = useAppStore.getState().setActiveGameId('genshin');
      expect(useAppStore.getState().activeGameId).toBeNull();
      expect(useAppStore.getState().requestedGameId).toBe('genshin');

      releaseBackend();
      await switching;
      expect(useAppStore.getState().activeGameId).toBe('genshin');
      expect(useAppStore.getState().requestedGameId).toBeNull();
    });

    it('publishes an accepted game without waiting for settings hydration', async () => {
      queryClient.setQueryData(settingsKeys.all, { active_game_id: 'old-game' });
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'set_active_game') {
          return Promise.resolve({
            game_id: 'genshin',
            generation: 1,
            phase: 'syncing',
            settings: settingsSnapshot({ active_game_id: 'genshin', revision: 1 }),
          });
        }
        if (command === 'get_settings') {
          return Promise.reject(new Error('settings temporarily unavailable'));
        }
        return Promise.reject(new Error(`Unexpected command: ${command}`));
      });

      await expect(
        useAppStore.getState().setActiveGameId('genshin', { deferWorkspacePrefetch: true }),
      ).resolves.toBeUndefined();

      expect(useAppStore.getState().activeGameId).toBe('genshin');
      expect(useAppStore.getState().requestedGameId).toBeNull();
      expect(
        queryClient.getQueryData<{ active_game_id: string }>(settingsKeys.all)?.active_game_id,
      ).toBe('genshin');
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(0);
    });

    it('does not block onboarding handoff on workspace cache warmers', async () => {
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'set_active_game') {
          return Promise.resolve({ game_id: 'genshin', generation: 1, phase: 'syncing' });
        }
        if (command === 'get_settings') {
          return Promise.resolve({ active_game_id: 'genshin' });
        }
        return Promise.reject(new Error(`Unexpected command: ${command}`));
      });

      await useAppStore.getState().setActiveGameId('genshin', { deferWorkspacePrefetch: true });

      expect(useAppStore.getState().activeGameId).toBe('genshin');
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith(
        'get_collection_runtime_descriptor',
        expect.anything(),
      );
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('list_collections', expect.anything());
    });

    it('does not let a superseded activation overwrite the latest game or settings cache', async () => {
      queryClient.setQueryData(settingsKeys.all, { active_game_id: 'old-game' });
      let resolveFirstActivation!: (result: GameActivationResult) => void;
      const firstActivation = new Promise<GameActivationResult>((resolve) => {
        resolveFirstActivation = resolve;
      });
      vi.mocked(invoke).mockImplementation((command, args) => {
        if (command === 'set_active_game') {
          const gameId = (args as { gameId: string | null }).gameId;
          if (gameId === 'genshin') {
            return firstActivation;
          }
          return Promise.resolve({
            game_id: gameId,
            generation: 12,
            phase: 'syncing',
            settings: settingsSnapshot({ active_game_id: gameId, revision: 2 }),
          });
        }
        if (command === 'get_settings') {
          return Promise.resolve({ active_game_id: 'star-rail' });
        }
        return Promise.resolve(null);
      });

      const firstSwitch = useAppStore.getState().setActiveGameId('genshin');
      const latestSwitch = useAppStore.getState().setActiveGameId('star-rail');
      expect(useAppStore.getState().requestedGameId).toBe('star-rail');
      await latestSwitch;
      resolveFirstActivation({
        game_id: 'genshin',
        generation: 11,
        phase: 'syncing',
        settings: settingsSnapshot({ active_game_id: 'genshin', revision: 1 }),
      });
      await firstSwitch;

      expect(useAppStore.getState().activeGameId).toBe('star-rail');
      expect(useAppStore.getState().requestedGameId).toBeNull();
      expect(
        queryClient.getQueryData<{ active_game_id: string }>(settingsKeys.all)?.active_game_id,
      ).toBe('star-rail');
      expect(
        vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_settings'),
      ).toHaveLength(0);
    });

    it('setActiveGameId resets selection, sidebar and explorer navigation state', async () => {
      useAppStore.setState({
        selectedObjectType: 'Character',
        sidebarSearchQuery: 'diluc',
        objectMetaFilters: { element: ['Pyro'] },
        objectStatusFilter: 'enabled',
        currentPath: ['Mods'],
        explorerSubPath: 'sub',
        explorerSearchQuery: 'q',
        explorerScrollOffset: 120,
        gridSelection: new Set(['mod-a']),
        selectedModPath: 'mod-a',
        workspacePreviewDirty: true,
        workspaceView: 'mods',
      });

      await useAppStore.getState().setActiveGameId('genshin');

      const s = useAppStore.getState();
      expect(s.activeGameId).toBe('genshin');
      expect(s.selectedObjectType).toBeNull();
      expect(s.sidebarSearchQuery).toBe('');
      expect(s.objectMetaFilters).toEqual({});
      expect(s.objectStatusFilter).toBe('all');
      expect(s.currentPath).toEqual([]);
      expect(s.explorerSubPath).toBeUndefined();
      expect(s.explorerSearchQuery).toBe('');
      expect(s.gridSelection.size).toBe(0);
      expect(s.selectedModPath).toBeNull();
      expect(s.workspacePreviewDirty).toBe(false);
      expect(s.workspaceDialogState).toEqual({ kind: 'none' });
      // Current behavior: these survive a game switch.
      expect(s.workspaceView).toBe('mods');
      expect(s.explorerScrollOffset).toBe(120);
    });
  });

  describe('persisted behavior settings', () => {
    it('rolls back the optimistic auto-close value when persistence fails', async () => {
      vi.mocked(invoke).mockRejectedValueOnce(new Error('settings write failed'));

      await useAppStore.getState().setAutoCloseLauncher(true);

      expect(useAppStore.getState().autoCloseLauncher).toBe(false);
      const toasts = useToastStore.getState().toasts;
      expect(toasts[toasts.length - 1]?.message).toContain('settings write failed');
    });
  });

  describe('sidebar / object list', () => {
    it('toggleCategoryCollapse adds then removes a category', () => {
      useAppStore.getState().toggleCategoryCollapse('Weapons');
      expect(useAppStore.getState().collapsedCategories.has('Weapons')).toBe(true);
      useAppStore.getState().toggleCategoryCollapse('Weapons');
      expect(useAppStore.getState().collapsedCategories.has('Weapons')).toBe(false);
    });
  });

  describe('layout / preview', () => {
    it('togglePreview flips and setPanelWidths sets both widths', () => {
      useAppStore.getState().togglePreview();
      expect(useAppStore.getState().isPreviewOpen).toBe(false);
      useAppStore.getState().setPanelWidths(300, 400);
      expect(useAppStore.getState().leftPanelWidth).toBe(300);
      expect(useAppStore.getState().rightPanelWidth).toBe(400);
    });

    it('setMobilePane updates directly', () => {
      useAppStore.getState().setMobilePane('details');
      expect(useAppStore.getState().mobileActivePane).toBe('details');
    });
  });

  describe('persist rehydration', () => {
    const merge = (persisted: unknown) =>
      useAppStore.persist.getOptions().merge!(persisted, useAppStore.getState());

    it('restores persisted keys and revives collapsedCategories as a Set', () => {
      const merged = merge({ leftPanelWidth: 420, collapsedCategories: ['Weapons', 'UI'] });

      expect(merged.leftPanelWidth).toBe(420);
      expect(merged.collapsedCategories).toBeInstanceOf(Set);
      expect(merged.collapsedCategories.has('Weapons')).toBe(true);
      // Untouched keys still come from the live store, actions included.
      expect(merged.rightPanelWidth).toBe(320);
      expect(typeof merged.setPanelWidths).toBe('function');
    });

    it('falls back to defaults when nothing was persisted', () => {
      const merged = merge(undefined);

      expect(merged.leftPanelWidth).toBe(260);
      expect(merged.collapsedCategories.size).toBe(0);
    });
  });

  describe('disk reconcile bookkeeping', () => {
    it('rejects stale runtime sync generations', () => {
      const store = useAppStore.getState();
      store.setRuntimeSyncStatus({
        game_id: 'g1',
        generation: 4,
        phase: 'running',
        cause: 'effective_mods_changed',
        message: null,
      });
      useAppStore.getState().setRuntimeSyncStatus({
        game_id: 'g1',
        generation: 3,
        phase: 'failed',
        cause: 'effective_mods_changed',
        message: 'stale failure',
      });
      useAppStore.getState().setRuntimeSyncStatus({
        game_id: 'g1',
        generation: 4,
        phase: 'succeeded',
        cause: 'effective_mods_changed',
        message: null,
      });
      useAppStore.getState().setRuntimeSyncStatus({
        game_id: 'g1',
        generation: 4,
        phase: 'queued',
        cause: 'effective_mods_changed',
        message: null,
      });

      expect(useAppStore.getState().runtimeSyncByGame.g1).toMatchObject({
        generation: 4,
        phase: 'succeeded',
      });
    });

    it('rejects stale activation generations after a rapid game switch', () => {
      const store = useAppStore.getState();
      store.setGameActivationStatus({
        game_id: 'g1',
        generation: 8,
        phase: 'syncing',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: null,
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 7,
        phase: 'ready',
        reconcile_revision: 12,
        runtime_sync_generation: 3,
        error: null,
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 8,
        phase: 'ready',
        reconcile_revision: 13,
        runtime_sync_generation: 4,
        error: null,
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 8,
        phase: 'syncing',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: null,
      });

      expect(useAppStore.getState().gameActivationByGame.g1).toMatchObject({
        generation: 8,
        phase: 'ready',
        reconcile_revision: 13,
      });

      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 9,
        phase: 'source_unavailable',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: 'Mods drive is unavailable',
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 9,
        phase: 'source_unavailable',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: null,
      });
      expect(useAppStore.getState().gameActivationByGame.g1.error).toBe(
        'Mods drive is unavailable',
      );

      useAppStore.getState().setGameActivationStatus({
        game_id: 'g2',
        generation: 10,
        phase: 'source_unavailable',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: null,
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g2',
        generation: 10,
        phase: 'source_unavailable',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: 'Detailed watcher failure',
      });
      expect(useAppStore.getState().gameActivationByGame.g2.error).toBe('Detailed watcher failure');
    });

    it('accepts a verified recovery for the same activation generation', () => {
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 11,
        phase: 'source_unavailable',
        reconcile_revision: 20,
        runtime_sync_generation: null,
        error: 'Watcher catch-up pending',
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 11,
        phase: 'ready',
        reconcile_revision: 21,
        runtime_sync_generation: 5,
        error: null,
      });
      expect(useAppStore.getState().gameActivationByGame.g1).toMatchObject({
        phase: 'ready',
        reconcile_revision: 21,
      });

      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 11,
        phase: 'source_unavailable',
        reconcile_revision: 20,
        runtime_sync_generation: null,
        error: 'Stale watcher failure',
      });
      expect(useAppStore.getState().gameActivationByGame.g1.phase).toBe('ready');
    });

    it('accepts a same-generation terminal failed update when reconcile_revision is null', () => {
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 12,
        phase: 'ready',
        reconcile_revision: 25,
        runtime_sync_generation: 3,
        error: null,
      });
      useAppStore.getState().setGameActivationStatus({
        game_id: 'g1',
        generation: 12,
        phase: 'failed',
        reconcile_revision: null,
        runtime_sync_generation: null,
        error: 'Activation crashed',
      });
      expect(useAppStore.getState().gameActivationByGame.g1).toMatchObject({
        phase: 'failed',
        error: 'Activation crashed',
      });
    });

    it('timestamp write clears pending and unavailable flags for that game', () => {
      useAppStore.getState().markDiskReconcilePending('g1', true);
      useAppStore.getState().setDiskSourceUnavailable('g1', 'gone');
      expect(useAppStore.getState().diskReconcileByGame.g1).toEqual({
        at: 0,
        pending: false,
        unavailable: 'gone',
        progress: null,
        revision: 0,
      });

      useAppStore.getState().setDiskReconcileTimestamp('g1', 1234);
      expect(useAppStore.getState().diskReconcileByGame.g1).toEqual({
        at: 1234,
        pending: false,
        unavailable: null,
        progress: null,
        revision: 0,
      });
    });

    it('preserves a newer conflict report and labels a newer empty report as external', () => {
      const store = useAppStore.getState();
      expect(
        store.applyFolderConflictReconcileResult(
          diskReconcileResult({
            reconcile_revision: 4,
            status: 'AppliedWithFolderConflicts',
            folder_conflicts: [folderConflict],
          }),
        ),
      ).toBe(true);

      expect(
        useAppStore
          .getState()
          .applyFolderConflictReconcileResult(diskReconcileResult({ reconcile_revision: 3 })),
      ).toBe(false);
      expect(useAppStore.getState().folderConflictReportsByGame.g1).toMatchObject({
        revision: 4,
        status: 'open',
        groups: [folderConflict],
      });

      expect(
        useAppStore
          .getState()
          .applyFolderConflictReconcileResult(diskReconcileResult({ reconcile_revision: 5 })),
      ).toBe(true);
      expect(useAppStore.getState().folderConflictReportsByGame.g1).toMatchObject({
        revision: 5,
        status: 'resolvedExternally',
        groups: [],
      });
      expect(
        useAppStore
          .getState()
          .applyFolderConflictReconcileResult(diskReconcileResult({ reconcile_revision: 5 })),
      ).toBe(false);
    });

    it('keeps an open conflict while the source is unavailable, then accepts a verified empty report', () => {
      const store = useAppStore.getState();
      expect(
        store.applyFolderConflictReconcileResult(
          diskReconcileResult({
            reconcile_revision: 1,
            status: 'AppliedWithFolderConflicts',
            folder_conflicts: [folderConflict],
          }),
        ),
      ).toBe(true);
      expect(
        useAppStore
          .getState()
          .applyFolderConflictReconcileResult(
            diskReconcileResult({ reconcile_revision: 2, status: 'SourceUnavailable' }),
          ),
      ).toBe(true);
      expect(useAppStore.getState().folderConflictReportsByGame.g1).toMatchObject({
        revision: 1,
        status: 'open',
        groups: [folderConflict],
      });

      expect(
        useAppStore
          .getState()
          .applyFolderConflictReconcileResult(
            diskReconcileResult({ reconcile_revision: 3, status: 'NeedsRenameConfirmation' }),
          ),
      ).toBe(true);
      expect(useAppStore.getState().folderConflictReportsByGame.g1).toMatchObject({
        revision: 3,
        status: 'resolvedExternally',
        groups: [],
      });
    });
  });

  describe('explorer prefs', () => {
    it('sort/view/search setters apply directly', () => {
      useAppStore.getState().setSortField('modified_at');
      useAppStore.getState().setSortOrder('desc');
      useAppStore.getState().setViewMode('list');
      useAppStore.getState().setExplorerSearch('abc');
      const s = useAppStore.getState();
      expect(s.sortField).toBe('modified_at');
      expect(s.sortOrder).toBe('desc');
      expect(s.viewMode).toBe('list');
      expect(s.explorerSearchQuery).toBe('abc');
    });

    it('updates the shared safety filter', () => {
      useAppStore.getState().setSafetyFilter('unsafe');

      expect(useAppStore.getState().safetyFilter).toBe('unsafe');
    });
  });
});
