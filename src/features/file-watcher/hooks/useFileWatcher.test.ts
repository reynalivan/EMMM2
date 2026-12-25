import { act, renderHook, waitFor } from '@testing-library/react';
import { listen } from '@tauri-apps/api/event';
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { applyDiskReconcileResult, useDiskReconcileCoordinator } from './useFileWatcher';
import { isPreviewAffected } from '../utils/reconcileSelection';
import type { DiskReconcileResult, GameActivationStatus } from '../../../shared/api/tauri/bindings';
import { commands } from '../../../shared/api/tauri/bindings';
import { runtimeQueryKeys } from '@/shared/lib/queryRefresh';
import { GameType, type GameConfig } from '@/entities/game';
import { modHealthKeys } from '@/entities/mod';
import { useAppStore } from '@/app/store';
import { workspaceKeys } from '@/features/workspace-runtime/@x/file-watcher';

vi.mock('../../../shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    reconcileDiskStateCmd: vi.fn(),
  },
}));

vi.mock('@/app/store', () => {
  const state = {
    workspaceView: 'mods',
    explorerSubPath: undefined as string | undefined,
    selectedObjectFolderPath: null as string | null,
    selectedModPath: null as string | null,
    gridSelection: new Set<string>(),
    diskReconcileByGame: {} as Record<
      string,
      { at: number; pending: boolean; unavailable: string | null; revision: number }
    >,
    gameActivationByGame: {} as Record<string, GameActivationStatus>,
    folderConflictsByGame: {},
    folderConflictReportsByGame: {},
    renameConfirmationsByGame: {},
    setDiskReconcileTimestamp: vi.fn(),
    setDiskReconcileProgress: vi.fn(),
    setDiskReconcileWarnings: vi.fn(),
    markDiskReconcilePending: vi.fn(),
    setDiskSourceUnavailable: vi.fn(),
    setFolderConflicts: vi.fn(),
    applyFolderConflictReconcileResult: vi.fn(() => true),
    takeStartupDiskReconcileResults: vi.fn(() => []),
    setRenameConfirmations: vi.fn(),
    setExplorerSubPath: vi.fn(),
    setCurrentPath: vi.fn(),
    setSelectedObjectFolderPath: vi.fn(),
    replaceGridSelections: vi.fn(),
    clearGridSelection: vi.fn(),
    // Workspace runtime slice: the bridge dispatches straight into the store.
    currentPath: [] as string[],
    mobileActivePane: 'sidebar' as const,
    workspacePreviewDirty: false,
    workspacePreviewTransition: { kind: 'idle', pendingTarget: null },
    workspaceDialogState: { kind: 'none' },
    dispatchWorkspaceRuntime: vi.fn(),
  };

  const useAppStore = Object.assign(
    vi.fn((selector?: (value: typeof state) => unknown) => (selector ? selector(state) : state)),
    {
      getState: vi.fn(() => state),
    },
  );

  return { useAppStore };
});

type MockEventHandler = (event: { payload: unknown }) => void;

function createActiveGame(): GameConfig {
  return {
    id: 'game-1',
    mod_path: 'E:/Mods',
    game_type: GameType.GIMI,
    name: 'Genshin',
    game_exe: 'game.exe',
    loader_exe: null,
    launch_args: null,
  };
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });

  return { promise, resolve, reject };
}

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    info: vi.fn(),
    warning: vi.fn(),
    upsert: vi.fn(),
  },
}));

function createResult(overrides: Partial<DiskReconcileResult>): DiskReconcileResult {
  return {
    game_id: 'game-1',
    reconcile_revision: 1,
    reason: 'WatcherBatch',
    changed_roots: [],
    objects_changed: false,
    folders_changed: false,
    collections_changed: false,
    runtime_file_changed: false,
    status: 'Applied',
    scan_scope: 'Scoped',
    folder_conflicts: [],
    rename_confirmations: [],
    error_message: null,
    thumbnail_roots: [],
    cleared_selection_paths: [],
    path_updates: [],
    pending_runtime_effects: {
      collections_dirty: false,
      overlay_refresh: false,
    },
    warnings: [],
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
    ...overrides,
  };
}

describe('applyDiskReconcileResult', () => {
  const queryClient = {
    invalidateQueries: vi.fn(),
    setQueriesData: vi.fn(),
    getQueryData: vi.fn(),
    setQueryData: vi.fn(),
    removeQueries: vi.fn(),
  };

  beforeEach(() => {
    vi.clearAllMocks();
    const state = useAppStore.getState();
    state.workspaceView = 'mods';
    state.selectedObjectFolderPath = null;
    state.selectedModPath = null;
    state.gridSelection = new Set();
    state.diskReconcileByGame = {};
  });

  it('ignores a stale reconcile report before applying runtime effects', () => {
    const state = useAppStore.getState();
    vi.mocked(state.applyFolderConflictReconcileResult).mockReturnValueOnce(false);

    expect(
      applyDiskReconcileResult(
        createResult({ folders_changed: true }),
        queryClient as unknown as import('@tanstack/react-query').QueryClient,
        createActiveGame(),
      ),
    ).toBe(false);

    expect(state.setDiskReconcileTimestamp).not.toHaveBeenCalled();
    expect(state.setDiskSourceUnavailable).not.toHaveBeenCalled();
    expect(state.setRenameConfirmations).not.toHaveBeenCalled();
    expect(queryClient.invalidateQueries).not.toHaveBeenCalled();
  });

  it('refreshes ObjectList when folders change', async () => {
    applyDiskReconcileResult(
      createResult({ folders_changed: true }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.workspaceViewModel,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.objectRows,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.objectCounts,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.folderStructure,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ predicate: expect.any(Function), refetchType: 'active' }),
    );
  });

  it('refreshes the shallow workspace after a no-op initial recovery', () => {
    applyDiskReconcileResult(
      createResult({ reason: 'StartupBoot' }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: workspaceKeys.all,
      refetchType: 'active',
    });
  });

  it('refetches active workspace data when a cached snapshot exposes a missed revision', async () => {
    const state = useAppStore.getState();
    state.diskReconcileByGame = {
      'game-1': { at: 1, pending: false, unavailable: null, progress: null, revision: 3 },
    };

    applyDiskReconcileResult(
      createResult({ reason: 'WindowRefocused', reconcile_revision: 5, scan_scope: 'None' }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.workspaceViewModel,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.collections,
      refetchType: 'active',
    });
  });

  it('invalidates an existing workspace cache when the first local revision jumps ahead', async () => {
    const client = new QueryClient();
    const key = workspaceKeys.explorerPages(null);
    client.setQueryData(key, { stale: true });

    applyDiskReconcileResult(
      createResult({ reason: 'ModsViewEntered', reconcile_revision: 5, scan_scope: 'None' }),
      client,
      createActiveGame(),
    );

    await waitFor(() => expect(client.getQueryState(key)?.isInvalidated).toBe(true));
  });

  it('invalidates Dashboard and Collections caches without a workspace cache on first revision', async () => {
    const client = new QueryClient();
    client.setQueryData(runtimeQueryKeys.dashboard, { stale: true });
    client.setQueryData(runtimeQueryKeys.collections, { stale: true });

    applyDiskReconcileResult(
      createResult({ reason: 'ModsViewEntered', reconcile_revision: 5, scan_scope: 'None' }),
      client,
      createActiveGame(),
    );

    await waitFor(() => {
      expect(client.getQueryState(runtimeQueryKeys.dashboard)?.isInvalidated).toBe(true);
      expect(client.getQueryState(runtimeQueryKeys.collections)?.isInvalidated).toBe(true);
    });
  });

  it('does not refresh active workspace data for another game snapshot', async () => {
    const client = new QueryClient();
    const key = workspaceKeys.explorerPages(null);
    client.setQueryData(key, { stale: true });

    applyDiskReconcileResult(
      createResult({ reason: 'ModsViewEntered', reconcile_revision: 5, scan_scope: 'None' }),
      client,
      { ...createActiveGame(), id: 'game-2' },
    );
    await Promise.resolve();

    expect(client.getQueryState(key)?.isInvalidated).toBe(false);
  });

  it('keeps same-revision cached snapshots silent', async () => {
    const state = useAppStore.getState();
    state.diskReconcileByGame = {
      'game-1': { at: 1, pending: false, unavailable: null, progress: null, revision: 5 },
    };
    vi.mocked(state.applyFolderConflictReconcileResult).mockReturnValueOnce(false);

    applyDiskReconcileResult(
      createResult({ reason: 'WindowRefocused', reconcile_revision: 5, scan_scope: 'None' }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).not.toHaveBeenCalled();
  });

  it('invalidates only scoped Health reports related to changed disk paths', async () => {
    const client = new QueryClient();
    const aliceReport = modHealthKeys.report('game-1', 'E:/Mods/Alice/Blue');
    const bobReport = modHealthKeys.report('game-1', 'E:/Mods/Bob/Green');
    client.setQueryData(aliceReport, { report: 'alice' });
    client.setQueryData(bobReport, { report: 'bob' });

    applyDiskReconcileResult(
      createResult({
        changed_roots: ['Alice'],
        thumbnail_roots: ['Alice'],
        path_updates: [{ from: 'Alice/Old', to: 'Alice/Blue', kind: 'Mod' }],
        cleared_selection_paths: ['Alice/Removed'],
      }),
      client,
      createActiveGame(),
    );

    await waitFor(() => {
      expect(client.getQueryState(aliceReport)?.isInvalidated).toBe(true);
    });
    expect(client.getQueryState(bobReport)?.isInvalidated).not.toBe(true);
  });

  it('invalidates every game Health report after a full discovery', async () => {
    const client = new QueryClient();
    const aliceReport = modHealthKeys.report('game-1', 'E:/Mods/Alice/Blue');
    const bobReport = modHealthKeys.report('game-1', 'E:/Mods/Bob/Green');
    client.setQueryData(aliceReport, { report: 'alice' });
    client.setQueryData(bobReport, { report: 'bob' });

    applyDiskReconcileResult(createResult({ scan_scope: 'Full' }), client, createActiveGame());

    await waitFor(() => {
      expect(client.getQueryState(aliceReport)?.isInvalidated).toBe(true);
      expect(client.getQueryState(bobReport)?.isInvalidated).toBe(true);
    });
  });

  it('keeps scoped Health invalidation targeted when the result is no longer active', async () => {
    const client = new QueryClient();
    const aliceReport = modHealthKeys.report('game-1', 'E:/Mods/Alice/Blue');
    const bobReport = modHealthKeys.report('game-1', 'E:/Mods/Bob/Green');
    client.setQueryData(aliceReport, { report: 'alice' });
    client.setQueryData(bobReport, { report: 'bob' });

    applyDiskReconcileResult(
      createResult({ changed_roots: ['Alice'] }),
      client,
      null,
      false,
      'E:/Mods',
    );

    await waitFor(() => {
      expect(client.getQueryState(aliceReport)?.isInvalidated).toBe(true);
    });
    expect(client.getQueryState(bobReport)?.isInvalidated).not.toBe(true);
  });

  it('keeps initial, repeated, and changed folder-conflict reports non-modal', () => {
    const state = useAppStore.getState();
    const group = {
      group_id: 'group-1',
      identity: 'alice/blue',
      display_name: 'Blue',
      candidates: [
        { path: 'E:/Mods/Alice/Blue', folder_name: 'Blue', base_name: 'Blue', is_enabled: true },
        {
          path: 'E:/Mods/Alice/DISABLED Blue',
          folder_name: 'DISABLED Blue',
          base_name: 'Blue',
          is_enabled: false,
        },
      ],
    };

    applyDiskReconcileResult(
      createResult({ status: 'AppliedWithFolderConflicts', folder_conflicts: [group] }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    // Re-delivering the same watcher report keeps the banner current without
    // stealing focus by reopening a dialog the user already dismissed.
    applyDiskReconcileResult(
      createResult({ status: 'AppliedWithFolderConflicts', folder_conflicts: [group] }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    const changedGroup = {
      ...group,
      candidates: group.candidates.map((candidate, index) =>
        index === 0 ? { ...candidate, is_enabled: false } : candidate,
      ),
    };
    applyDiskReconcileResult(
      createResult({ status: 'AppliedWithFolderConflicts', folder_conflicts: [changedGroup] }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    expect(state.applyFolderConflictReconcileResult).toHaveBeenCalledWith(
      expect.objectContaining({ folder_conflicts: [group] }),
    );
    expect(state.dispatchWorkspaceRuntime).not.toHaveBeenCalledWith({
      type: 'DIALOG_OPENED',
      dialog: { kind: 'folderConflicts' },
    });
    expect(state.setDiskReconcileTimestamp).toHaveBeenCalled();
  });

  it('refreshes safe workspace data while retaining an applied conflict report', async () => {
    const state = useAppStore.getState();
    const group = {
      group_id: 'group-safe-scope',
      identity: 'alice/blue',
      display_name: 'Blue',
      candidates: [
        { path: 'E:/Mods/Alice/Blue', folder_name: 'Blue', base_name: 'Blue', is_enabled: true },
        {
          path: 'E:/Mods/Alice/DISABLED Blue',
          folder_name: 'DISABLED Blue',
          base_name: 'Blue',
          is_enabled: false,
        },
      ],
    };

    applyDiskReconcileResult(
      createResult({
        status: 'AppliedWithFolderConflicts',
        folder_conflicts: [group],
        folders_changed: true,
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    await Promise.resolve();

    expect(state.applyFolderConflictReconcileResult).toHaveBeenCalledWith(
      expect.objectContaining({ folder_conflicts: [group] }),
    );
    expect(state.setDiskReconcileTimestamp).toHaveBeenCalled();
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.folderStructure,
      refetchType: 'active',
    });
  });

  it('stores and auto-opens each new rename-confirmation report once', () => {
    const state = useAppStore.getState();
    const group = {
      group_id: 'rename-group-1',
      kind: 'Mod' as const,
      reason: 'MissingIdentity' as const,
      scope_key: 'alice',
      previous_paths: ['Alice/Old'],
      current_paths: ['Alice/New'],
      previous_path_count: 1,
      current_path_count: 1,
      candidates_truncated: false,
    };
    const result = createResult({
      status: 'NeedsRenameConfirmation',
      rename_confirmations: [group],
    });

    applyDiskReconcileResult(
      result,
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    applyDiskReconcileResult(
      result,
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    expect(state.setRenameConfirmations).toHaveBeenCalledWith('game-1', [group]);
    expect(state.dispatchWorkspaceRuntime).toHaveBeenCalledTimes(1);
    expect(state.dispatchWorkspaceRuntime).toHaveBeenCalledWith({
      type: 'DIALOG_OPENED',
      dialog: { kind: 'renameConfirmations' },
    });
    expect(state.setDiskReconcileTimestamp).not.toHaveBeenCalled();
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ predicate: expect.any(Function), refetchType: 'active' }),
    );
  });

  it('refreshes ObjectList when path updates rewrite object-relative paths', async () => {
    applyDiskReconcileResult(
      createResult({
        path_updates: [{ from: 'Old/Object', to: 'New/Object', kind: 'Object' }],
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.workspaceViewModel,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.objectRows,
      refetchType: 'active',
    });
  });

  it('rewrites store selection paths before publishing reconcile refresh', async () => {
    const queryClientWithCache = new QueryClient();
    const oldPath = 'E:/Mods/ALBEDO/Variant';
    const newPath = 'E:/Mods/ALBEDO/Variant Renamed';

    applyDiskReconcileResult(
      createResult({
        path_updates: [{ from: 'ALBEDO/Variant', to: 'ALBEDO/Variant Renamed', kind: 'Mod' }],
      }),
      queryClientWithCache,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );

    // Invalidation-only: the cached view model is refetched, not patched; the
    // store selection is what must follow the rename synchronously.
    expect(useAppStore.getState().replaceGridSelections).toHaveBeenCalledWith([
      { oldPath, newPath },
    ]);
  });

  it('invalidates thumbnail queries when watcher reports thumbnail roots', async () => {
    applyDiskReconcileResult(
      createResult({
        thumbnail_roots: ['Albedo'],
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    const predicateCalls = (
      queryClient.invalidateQueries as ReturnType<typeof vi.fn>
    ).mock.calls.filter(([arg]) => typeof arg?.predicate === 'function');
    expect(
      predicateCalls.some(([arg]) =>
        arg.predicate({ queryKey: ['thumbnails', 'e:/mods/albedo/skin1', 'game-1'] }),
      ),
    ).toBe(true);
    expect(
      predicateCalls.some(([arg]) =>
        arg.predicate({ queryKey: ['thumbnails', 'e:/mods/amber/skin1', 'game-1'] }),
      ),
    ).toBe(false);
  });

  it('refreshes metadata and preview queries when a runtime file changes on disk', async () => {
    const state = useAppStore.getState();
    state.selectedModPath = 'E:/Mods/ALBEDO/Variant';

    applyDiskReconcileResult(
      createResult({
        changed_roots: ['ALBEDO'],
        runtime_file_changed: true,
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.workspaceViewModel,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.folderMetadata,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.previewDetails,
      refetchType: 'active',
    });
  });

  it('records unavailable disk source without refreshing runtime queries', async () => {
    const { useAppStore } = await import('@/app/store');
    const state = useAppStore.getState();

    applyDiskReconcileResult(
      createResult({
        status: 'SourceUnavailable',
        error_message: 'Disk Reconcile mods path is unavailable: E:/Missing',
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Missing',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    expect(state.setDiskSourceUnavailable).toHaveBeenCalledWith(
      'game-1',
      'Disk Reconcile mods path is unavailable: E:/Missing',
    );
    expect(queryClient.invalidateQueries).not.toHaveBeenCalled();
  });

  it('clears unavailable disk source after a successful applied result', async () => {
    const { useAppStore } = await import('@/app/store');
    const state = useAppStore.getState();

    applyDiskReconcileResult(
      createResult({ objects_changed: true }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    expect(state.setDiskSourceUnavailable).toHaveBeenCalledWith('game-1', null);
  });

  it('uses active refresh for collections and dashboard scopes changed by reconcile', async () => {
    applyDiskReconcileResult(
      createResult({
        collections_changed: true,
        runtime_file_changed: true,
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );
    await Promise.resolve();

    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.collections,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.dashboard,
      refetchType: 'active',
    });
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: runtimeQueryKeys.activeKeybindings,
      refetchType: 'active',
    });
  });

  it('includes collection reference impact in the external change toast', async () => {
    const { toast } = await import('@/shared/ui/toast');

    applyDiskReconcileResult(
      createResult({
        collections_changed: true,
        collection_reference_impact: {
          affected_collection_count: 1,
          affected_collection_names: ['Preset A'],
          rewritten_paths: [{ from: 'AINOZ/Old', to: 'AINOZ/New' }],
          missing_paths: [],
        },
        change_summary: {
          object_changes: { added: 0, removed: 0, renamed: 0, modified: 0 },
          mod_changes: { added: 0, removed: 0, renamed: 1, modified: 0 },
          object_sample_names: [],
          mod_sample_names: ['New'],
          has_user_visible_changes: true,
        },
      }),
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      {
        id: 'game-1',
        mod_path: 'E:/Mods',
        game_type: GameType.GIMI,
        name: 'Genshin',
        game_exe: 'game.exe',
        loader_exe: null,
        launch_args: null,
      },
    );

    expect(toast.upsert).toHaveBeenCalledWith(
      'watcher-external-changes:game-1',
      'info',
      expect.stringContaining('Updated references in 1 collection: Preset A'),
      5000,
    );
  });

  it('surfaces a nonfatal warning when committed runtime effects remain pending', async () => {
    const { toast } = await import('@/shared/ui/toast');

    const result = createResult({
      pending_runtime_effects: {
        collections_dirty: true,
        overlay_refresh: false,
      },
      warnings: [
        {
          kind: 'RuntimeEffectsPending',
          message: 'Collection runtime refresh will be retried',
        },
      ],
    });

    applyDiskReconcileResult(
      result,
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );
    applyDiskReconcileResult(
      result,
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    expect(toast.upsert).toHaveBeenCalledWith(
      'reconcile-warning:game-1',
      'warning',
      'Disk changes were applied, but runtime refresh is still pending.',
      5000,
      expect.objectContaining({ label: 'View' }),
    );
    expect(toast.upsert).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().setDiskReconcileWarnings).toHaveBeenCalledWith(
      'game-1',
      result.warnings,
    );
  });

  it('reports pending indexing validation after an applied disk mutation', async () => {
    const { toast } = await import('@/shared/ui/toast');
    const result = createResult({
      warnings: [
        { kind: 'RuntimeEffectsPending', message: 'Runtime refresh pending' },
        { kind: 'AuthorityPending', message: 'Watcher authority pending' },
      ],
    });

    applyDiskReconcileResult(
      result,
      queryClient as unknown as import('@tanstack/react-query').QueryClient,
      createActiveGame(),
    );

    expect(toast.upsert).toHaveBeenCalledWith(
      'reconcile-warning:game-1',
      'warning',
      'Disk changes were applied, but indexing validation is still pending.',
      5000,
      expect.objectContaining({ label: 'View' }),
    );
  });
});

describe('isPreviewAffected', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    const state = useAppStore.getState();
    state.selectedObjectFolderPath = null;
    state.selectedModPath = null;
    state.gridSelection = new Set();
  });

  it('uses selectedModPath when grid selection is empty', () => {
    const state = useAppStore.getState();
    state.selectedModPath = 'E:/Mods/ALBEDO/Variant';

    expect(
      isPreviewAffected(
        createResult({
          changed_roots: ['ALBEDO'],
        }),
        createActiveGame(),
      ),
    ).toBe(true);
  });
});

describe('useDiskReconcileCoordinator', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    const state = useAppStore.getState();
    state.workspaceView = 'mods';
    state.diskReconcileByGame = {};
    state.gameActivationByGame = {};
  });

  it('checks authority without pending UI when opening a ready game', async () => {
    const state = useAppStore.getState();
    state.gameActivationByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 1,
        phase: 'ready',
        reconcile_revision: 4,
        runtime_sync_generation: null,
        error: null,
      },
    };
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState.mockResolvedValueOnce(
      createResult({ reason: 'ModsViewEntered', reconcile_revision: 4, scan_scope: 'None' }),
    );
    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));
    expect(reconcileDiskState).toHaveBeenCalledWith('game-1', 'ModsViewEntered', null, false);
    expect(state.markDiskReconcilePending).not.toHaveBeenCalled();
  });

  it('uses silent authority checks on focus even after the former TTL expires', async () => {
    const state = useAppStore.getState();
    state.gameActivationByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 1,
        phase: 'ready',
        reconcile_revision: 4,
        runtime_sync_generation: null,
        error: null,
      },
    };
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const now = vi.spyOn(Date, 'now').mockReturnValue(1_000);
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockResolvedValueOnce(
        createResult({ reason: 'ModsViewEntered', reconcile_revision: 4, scan_scope: 'None' }),
      )
      .mockResolvedValueOnce(
        createResult({ reason: 'WindowRefocused', reconcile_revision: 4, scan_scope: 'None' }),
      );

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(eventHandlers['tauri://focus']).toBeDefined());
    now.mockReturnValue(10_000);
    act(() => eventHandlers['tauri://focus']({ payload: null }));

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WindowRefocused', null, false);
    expect(state.markDiskReconcilePending).not.toHaveBeenCalled();
    now.mockRestore();
  });

  it('refetches missed disk changes from an authoritative snapshot after remount', async () => {
    const state = useAppStore.getState();
    state.workspaceView = 'settings';
    state.diskReconcileByGame = {
      'game-1': { at: 1, pending: false, unavailable: null, progress: null, revision: 3 },
    };
    state.gameActivationByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 1,
        phase: 'ready',
        reconcile_revision: 3,
        runtime_sync_generation: null,
        error: null,
      },
    };
    const queryClient = new QueryClient();
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    const firstMount = renderHook(() =>
      useDiskReconcileCoordinator(createActiveGame(), queryClient),
    );
    firstMount.unmount();

    state.workspaceView = 'mods';
    reconcileDiskState.mockResolvedValueOnce(
      createResult({ reason: 'ModsViewEntered', reconcile_revision: 5, scan_scope: 'None' }),
    );
    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), queryClient));

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(invalidate).toHaveBeenCalledWith({
        queryKey: runtimeQueryKeys.workspaceViewModel,
        refetchType: 'active',
      }),
    );
  });

  it('applies reconcile events buffered during startup after registering its listener', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    const state = useAppStore.getState();
    const appliedReconcile = state.applyFolderConflictReconcileResult as ReturnType<typeof vi.fn>;
    let registerDiskListener!: (unlisten: () => void) => void;
    const diskListenerReady = new Promise<() => void>((resolve) => {
      registerDiskListener = resolve;
    });
    const startupResults = [
      createResult({
        reconcile_revision: 1,
        reason: 'GameSwitched',
        path_updates: [{ from: 'A', to: 'B', kind: 'Mod' }],
      }),
      createResult({
        reconcile_revision: 2,
        reason: 'WatcherBatch',
        path_updates: [{ from: 'B', to: 'C', kind: 'Mod' }],
      }),
    ];
    const takeStartupResults = state.takeStartupDiskReconcileResults as ReturnType<typeof vi.fn>;
    takeStartupResults.mockReturnValueOnce(startupResults);
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        if (event === 'disk_reconcile:result') {
          return diskListenerReady;
        }
        return Promise.resolve(vi.fn());
      },
    );
    (commands.reconcileDiskStateCmd as unknown as ReturnType<typeof vi.fn>).mockResolvedValue(
      createResult({ reconcile_revision: 100, reason: 'ModsViewEntered' }),
    );

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));

    await waitFor(() => expect(eventHandlers['disk_reconcile:result']).toBeTypeOf('function'));
    eventHandlers['disk_reconcile:result']({
      payload: createResult({
        reconcile_revision: 3,
        reason: 'WatcherBatch',
        path_updates: [{ from: 'C', to: 'D', kind: 'Mod' }],
      }),
    });
    registerDiskListener(vi.fn());

    await waitFor(() => expect(takeStartupResults).toHaveBeenCalledWith('game-1'));
    await waitFor(() => {
      const appliedRevisions = appliedReconcile.mock.calls
        .map(([result]) => result.reconcile_revision)
        .filter((revision) => revision <= 3);
      expect(appliedRevisions).toEqual([1, 2, 3]);
    });
  });

  it('turns queued focus into a silent check after the current reconcile makes the game clean', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockReturnValueOnce(firstRefresh.promise)
      .mockResolvedValueOnce(createResult({ reason: 'WindowRefocused', scan_scope: 'None' }));

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    await act(async () => {
      eventHandlers['tauri://focus']({ payload: null });
    });

    expect(reconcileDiskState).toHaveBeenCalledTimes(1);

    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WindowRefocused', null, false);
  });

  it('repairs watcher overflow reported while a reconcile is in flight', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockReturnValueOnce(firstRefresh.promise)
      .mockResolvedValueOnce(createResult({ reconcile_revision: 2, reason: 'WatcherBatch' }));
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    act(() => {
      eventHandlers['mod_watch:event']({
        payload: {
          type: 'Error',
          game_id: 'game-1',
          path: 'E:/Mods/OverflowDuringScan',
          error: 'overflow',
        },
      });
    });

    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WatcherBatch', null, true);
    consoleError.mockRestore();
  });

  it('accepts a full repair event before its duplicate command response', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const appliedRevisions = new Set<number>();
    vi.mocked(useAppStore.getState().applyFolderConflictReconcileResult).mockImplementation(
      (result) => {
        if (appliedRevisions.has(result.reconcile_revision)) {
          return false;
        }
        appliedRevisions.add(result.reconcile_revision);
        useAppStore.getState().diskReconcileByGame[result.game_id] = {
          at: 0,
          pending: false,
          unavailable: null,
          progress: null,
          revision: result.reconcile_revision,
        };
        return true;
      },
    );
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const repairRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockReturnValueOnce(firstRefresh.promise)
      .mockReturnValueOnce(repairRefresh.promise)
      .mockResolvedValueOnce(
        createResult({ reconcile_revision: 2, reason: 'WindowRefocused', scan_scope: 'None' }),
      );
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    act(() => {
      eventHandlers['mod_watch:event']({
        payload: {
          type: 'Error',
          game_id: 'game-1',
          path: 'E:/Mods/RepairEvent',
          error: 'overflow',
        },
      });
    });
    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));

    const repaired = createResult({ reconcile_revision: 2, reason: 'WatcherBatch' });
    act(() => eventHandlers['disk_reconcile:result']({ payload: repaired }));
    await act(async () => {
      repairRefresh.resolve(repaired);
      await repairRefresh.promise;
    });
    act(() => eventHandlers['tauri://focus']({ payload: null }));

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(3));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WindowRefocused', null, false);
    consoleError.mockRestore();
  });

  it('finishes A, skips queued B, then reconciles the latest C context', async () => {
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockReturnValueOnce(firstRefresh.promise)
      .mockResolvedValueOnce(createResult({ game_id: 'game-3', reason: 'GameSwitched' }));
    const gameA = createActiveGame();
    const gameB = { ...gameA, id: 'game-2', mod_path: 'F:/Mods' };
    const gameC = { ...gameA, id: 'game-3', mod_path: 'G:/Mods' };

    const { rerender } = renderHook(
      ({ game }: { game: GameConfig | null }) =>
        useDiskReconcileCoordinator(game, new QueryClient()),
      { initialProps: { game: gameA } },
    );
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    rerender({ game: gameB });
    rerender({ game: gameC });
    expect(reconcileDiskState.mock.calls.map(([gameId]) => gameId)).toEqual(['game-1']);

    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState.mock.calls.map(([gameId]) => gameId)).toEqual(['game-1', 'game-3']);
  });

  it('replaces a queued refresh when the active mods root changes within one game', async () => {
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockReturnValueOnce(firstRefresh.promise)
      .mockResolvedValueOnce(createResult({ reason: 'GameSwitched' }));
    const game = createActiveGame();

    const { rerender } = renderHook(
      ({ activeGame }: { activeGame: GameConfig | null }) =>
        useDiskReconcileCoordinator(activeGame, new QueryClient()),
      { initialProps: { activeGame: game } },
    );
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    rerender({ activeGame: { ...game, mod_path: 'F:/Mods' } });
    rerender({ activeGame: { ...game, mod_path: 'G:/Mods' } });

    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'ModsViewEntered', null, true);
    expect(useAppStore.getState().applyFolderConflictReconcileResult).toHaveBeenCalledTimes(1);
  });

  it('does not start a queued refresh after the coordinator unmounts', async () => {
    const firstRefresh = createDeferred<DiskReconcileResult>();
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState.mockReturnValueOnce(firstRefresh.promise);
    const gameA = createActiveGame();
    const gameB = { ...gameA, id: 'game-2', mod_path: 'F:/Mods' };

    const { rerender, unmount } = renderHook(
      ({ game }: { game: GameConfig | null }) =>
        useDiskReconcileCoordinator(game, new QueryClient()),
      { initialProps: { game: gameA } },
    );
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));
    rerender({ game: gameB });
    unmount();

    await act(async () => {
      firstRefresh.resolve(createResult({ reason: 'ModsViewEntered' }));
      await firstRefresh.promise;
    });
    expect(reconcileDiskState).toHaveBeenCalledTimes(1);
  });

  it('keeps a rename-confirmation game unhydrated and forces the next repair to be full', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockResolvedValueOnce(
        createResult({ status: 'NeedsRenameConfirmation', rename_confirmations: [] }),
      )
      .mockResolvedValueOnce(createResult({ reason: 'WindowRefocused' }));

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));
    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(1));

    await act(async () => {
      eventHandlers['tauri://focus']({ payload: null });
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WindowRefocused', null, true);
  });

  it('clears failed reconcile progress and marks the next refresh as a full repair', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    const reconcileDiskState = commands.reconcileDiskStateCmd as unknown as ReturnType<
      typeof vi.fn
    >;
    reconcileDiskState
      .mockRejectedValueOnce(new Error('database temporarily unavailable'))
      .mockResolvedValueOnce(createResult({ reason: 'WindowRefocused' }));

    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { toast } = await import('@/shared/ui/toast');
    const state = useAppStore.getState();
    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));

    await waitFor(() =>
      expect(state.setDiskReconcileProgress).toHaveBeenCalledWith('game-1', null),
    );
    expect(state.markDiskReconcilePending).toHaveBeenLastCalledWith('game-1', true);
    expect(toast.upsert).toHaveBeenCalledTimes(1);
    expect(toast.upsert).toHaveBeenCalledWith(
      'disk-sync-failed:game-1',
      'warning',
      expect.any(String),
      6000,
      expect.objectContaining({ label: 'Retry' }),
    );

    act(() => {
      eventHandlers['tauri://focus']({ payload: null });
    });

    await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(2));
    expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WindowRefocused', null, true);
    consoleError.mockRestore();
  });

  it('deduplicates identical watcher errors for the same game and path for twenty seconds', async () => {
    const eventHandlers: Record<string, MockEventHandler> = {};
    (listen as unknown as ReturnType<typeof vi.fn>).mockImplementation(
      (event: string, callback: MockEventHandler) => {
        eventHandlers[event] = callback;
        return Promise.resolve(vi.fn());
      },
    );
    (commands.reconcileDiskStateCmd as unknown as ReturnType<typeof vi.fn>).mockResolvedValue(
      createResult({}),
    );
    const now = vi.spyOn(Date, 'now').mockReturnValue(1_000);
    const { toast } = await import('@/shared/ui/toast');

    renderHook(() => useDiskReconcileCoordinator(createActiveGame(), new QueryClient()));
    await waitFor(() => expect(eventHandlers['mod_watch:event']).toBeDefined());

    act(() => {
      eventHandlers['mod_watch:event']({
        payload: { type: 'Error', game_id: 'game-1', path: 'E:/Mods', error: 'overflow' },
      });
      eventHandlers['mod_watch:event']({
        payload: { type: 'Error', game_id: 'game-1', path: 'E:/Mods', error: 'overflow' },
      });
    });
    expect(toast.warning).toHaveBeenCalledTimes(1);

    now.mockReturnValue(15_000);
    act(() => {
      eventHandlers['mod_watch:event']({
        payload: { type: 'Error', game_id: 'game-1', path: 'E:/Mods', error: 'overflow' },
      });
    });
    expect(toast.warning).toHaveBeenCalledTimes(1);

    now.mockReturnValue(36_001);
    act(() => {
      eventHandlers['mod_watch:event']({
        payload: { type: 'Error', game_id: 'game-1', path: 'E:/Mods', error: 'overflow' },
      });
    });
    expect(toast.warning).toHaveBeenCalledTimes(2);
    now.mockRestore();
  });

  describe('background recovery after a failed watcher refresh', () => {
    let eventHandlers: Record<string, MockEventHandler>;

    beforeEach(() => {
      eventHandlers = {};
      vi.mocked(listen).mockImplementation((event, callback) => {
        eventHandlers[event] = callback as MockEventHandler;
        return Promise.resolve(vi.fn());
      });
      const state = useAppStore.getState();
      vi.mocked(state.applyFolderConflictReconcileResult).mockImplementation((result) => {
        if (
          result.reconcile_revision <= (state.diskReconcileByGame[result.game_id]?.revision ?? 0)
        ) {
          return false;
        }
        state.diskReconcileByGame[result.game_id] = {
          at: 0,
          pending: false,
          unavailable: null,
          progress: null,
          revision: result.reconcile_revision,
        };
        return true;
      });
      vi.mocked(state.markDiskReconcilePending).mockImplementation((gameId, pending) => {
        state.diskReconcileByGame[gameId] = {
          ...state.diskReconcileByGame[gameId],
          pending,
        };
      });
      vi.spyOn(console, 'error').mockImplementation(() => undefined);
    });

    afterEach(() => {
      vi.mocked(useAppStore.getState().applyFolderConflictReconcileResult)
        .mockReset()
        .mockReturnValue(true);
      vi.mocked(useAppStore.getState().markDiskReconcilePending).mockReset();
      vi.restoreAllMocks();
    });

    async function startFailedWatcherRefresh() {
      const reconcileDiskState = vi.mocked(commands.reconcileDiskStateCmd);
      reconcileDiskState
        .mockResolvedValueOnce(createResult({ reconcile_revision: 1 }))
        .mockRejectedValueOnce(new Error('transient database failure'));
      const game = createActiveGame();
      const queryClient = new QueryClient();
      const hook = renderHook(
        ({ activeGame }: { activeGame: GameConfig }) =>
          useDiskReconcileCoordinator(activeGame, queryClient),
        { initialProps: { activeGame: game } },
      );
      const state = useAppStore.getState();
      await waitFor(() => expect(state.diskReconcileByGame['game-1']?.revision).toBe(1));

      act(() => {
        eventHandlers['mod_watch:event']({
          payload: { type: 'Error', game_id: 'game-1', error: 'overflow' },
        });
      });
      await waitFor(() =>
        expect(state.setDiskReconcileProgress).toHaveBeenCalledWith('game-1', null),
      );
      expect(reconcileDiskState).toHaveBeenCalledTimes(2);
      return { reconcileDiskState, game, queryClient, hook, state };
    }

    it('settles pending through one authority refresh after independent full recovery', async () => {
      const { reconcileDiskState, state, hook, queryClient } = await startFailedWatcherRefresh();
      const authorityRefresh = createDeferred<DiskReconcileResult>();
      const recovered = createResult({ reconcile_revision: 2, scan_scope: 'Full' });
      reconcileDiskState.mockReturnValueOnce(authorityRefresh.promise);

      act(() => eventHandlers['disk_reconcile:result']({ payload: recovered }));
      expect(state.diskReconcileByGame['game-1'].pending).toBe(true);
      await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(3));
      expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WatcherBatch', null, true);

      const latestRecovery = createResult({ reconcile_revision: 3, scan_scope: 'Full' });
      act(() => eventHandlers['disk_reconcile:result']({ payload: latestRecovery }));
      await act(async () => {
        authorityRefresh.resolve(latestRecovery);
        await authorityRefresh.promise;
      });
      expect(state.diskReconcileByGame['game-1']).toMatchObject({ revision: 3, pending: false });
      expect(reconcileDiskState).toHaveBeenCalledTimes(3);
      hook.unmount();
      queryClient.clear();
    });

    it('does not retry its own recovery event when the command response fails', async () => {
      const { reconcileDiskState, state, hook, queryClient } = await startFailedWatcherRefresh();
      const authorityRefresh = createDeferred<DiskReconcileResult>();
      reconcileDiskState.mockReturnValueOnce(authorityRefresh.promise);
      act(() =>
        eventHandlers['disk_reconcile:result']({
          payload: createResult({ reconcile_revision: 2, scan_scope: 'Full' }),
        }),
      );
      act(() =>
        eventHandlers['disk_reconcile:result']({
          payload: createResult({ reconcile_revision: 3, scan_scope: 'Full' }),
        }),
      );
      await act(async () => {
        authorityRefresh.reject(new Error('authority response temporarily unavailable'));
        await authorityRefresh.promise.catch(() => undefined);
      });
      expect(reconcileDiskState).toHaveBeenCalledTimes(3);
      expect(state.diskReconcileByGame['game-1'].pending).toBe(true);
      hook.unmount();
      queryClient.clear();
    });

    it('retains a later watcher failure until the refresh capturing that failure finishes', async () => {
      const { reconcileDiskState, state, hook, queryClient } = await startFailedWatcherRefresh();
      const authorityRefresh = createDeferred<DiskReconcileResult>();
      const latestFailureRefresh = createDeferred<DiskReconcileResult>();
      reconcileDiskState
        .mockReturnValueOnce(authorityRefresh.promise)
        .mockReturnValueOnce(latestFailureRefresh.promise);
      const recovery = createResult({ reconcile_revision: 2, scan_scope: 'Full' });
      act(() => eventHandlers['disk_reconcile:result']({ payload: recovery }));
      act(() => {
        eventHandlers['mod_watch:event']({
          payload: { type: 'Error', game_id: 'game-1', error: 'later overflow' },
        });
      });
      await act(async () => {
        authorityRefresh.resolve(recovery);
        await authorityRefresh.promise;
      });
      expect(state.diskReconcileByGame['game-1'].pending).toBe(true);
      expect(reconcileDiskState).toHaveBeenCalledTimes(4);
      expect(reconcileDiskState).toHaveBeenLastCalledWith('game-1', 'WatcherBatch', null, true);
      await act(async () => {
        latestFailureRefresh.resolve(createResult({ reconcile_revision: 3, scan_scope: 'Full' }));
        await latestFailureRefresh.promise;
      });
      expect(state.diskReconcileByGame['game-1'].pending).toBe(false);
      expect(reconcileDiskState).toHaveBeenCalledTimes(4);
      hook.unmount();
      queryClient.clear();
    });

    it.each(['game switch', 'root switch', 'unmount'] as const)(
      'does not schedule a background recovery through a listener retained after %s',
      async (contextChange) => {
        const { reconcileDiskState, game, hook, queryClient } = await startFailedWatcherRefresh();
        const previousHandler = eventHandlers['disk_reconcile:result'];
        if (contextChange === 'unmount') {
          hook.unmount();
        } else {
          reconcileDiskState.mockResolvedValueOnce(
            createResult({
              game_id: contextChange === 'game switch' ? 'game-2' : 'game-1',
              reconcile_revision: 2,
              scan_scope: 'Full',
            }),
          );
          hook.rerender({
            activeGame: {
              ...game,
              id: contextChange === 'game switch' ? 'game-2' : game.id,
              mod_path: 'F:/Mods',
            },
          });
        }
        const expectedRefreshCount = contextChange === 'unmount' ? 2 : 3;
        await waitFor(() => expect(reconcileDiskState).toHaveBeenCalledTimes(expectedRefreshCount));
        await act(async () => {
          previousHandler({ payload: createResult({ reconcile_revision: 3, scan_scope: 'Full' }) });
          await Promise.resolve();
        });
        expect(reconcileDiskState).toHaveBeenCalledTimes(expectedRefreshCount);
        hook.unmount();
        queryClient.clear();
      },
    );

    it('scopes thumbnail and preview-images invalidation to matching game and thumbnail_roots', () => {
      const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
      const spy = vi.spyOn(qc, 'invalidateQueries');
      const result = createResult({
        game_id: 'game-1',
        scan_scope: 'Scoped',
        thumbnail_roots: ['Raiden'],
      });

      applyDiskReconcileResult(result, qc, createActiveGame());

      const thumbnailPredicate = spy.mock.calls
        .map(([args]) =>
          typeof args === 'object' && args !== null && 'predicate' in args
            ? (args as { predicate: (query: { queryKey: readonly unknown[] }) => boolean })
                .predicate
            : undefined,
        )
        .filter((fn): fn is (query: { queryKey: readonly unknown[] }) => boolean => Boolean(fn))
        .find((fn) => fn({ queryKey: ['thumbnails', 'e:/mods/raiden/mod1', 'game-1'] }));

      expect(thumbnailPredicate).toBeDefined();
      expect(
        thumbnailPredicate!({ queryKey: ['thumbnails', 'e:/mods/raiden/mod1', 'game-2'] }),
      ).toBe(false);
      expect(
        thumbnailPredicate!({ queryKey: ['details', 'preview-images', 'e:/mods/raiden/mod1'] }),
      ).toBe(true);
      expect(
        thumbnailPredicate!({ queryKey: ['details', 'preview-images', 'e:/mods/ayaka/mod2'] }),
      ).toBe(false);
      qc.clear();
    });

    it('matches relative selectedObjectFolderPath in isPreviewAffected when object rewrites', () => {
      const state = useAppStore.getState();
      state.selectedModPath = 'E:/Mods/Alice/Blue';
      state.selectedObjectFolderPath = 'Alice';

      expect(
        isPreviewAffected(
          createResult({
            path_updates: [{ kind: 'Object', from: 'Alice', to: 'DISABLED Alice' }],
          }),
          createActiveGame(),
        ),
      ).toBe(true);
    });

    it('triggers ModsViewEntered reconcile after gameActivation transitions from syncing to ready', async () => {
      const reconcileDiskState = vi.mocked(commands.reconcileDiskStateCmd);
      reconcileDiskState.mockResolvedValue(createResult({ reconcile_revision: 2 }));
      const game = createActiveGame();
      const state = useAppStore.getState();
      state.workspaceView = 'mods';
      state.gameActivationByGame = {
        'game-1': { phase: 'syncing' } as unknown as GameActivationStatus,
      };

      const qc = new QueryClient();
      const hook = renderHook(
        ({ activeGame }: { activeGame: GameConfig }) => useDiskReconcileCoordinator(activeGame, qc),
        { initialProps: { activeGame: game } },
      );

      await Promise.resolve();
      expect(reconcileDiskState).not.toHaveBeenCalled();

      state.gameActivationByGame = {
        'game-1': {
          phase: 'ready',
          reconcile_revision: null,
        } as unknown as GameActivationStatus,
      };
      hook.rerender({ activeGame: game });

      await waitFor(() =>
        expect(reconcileDiskState).toHaveBeenCalledWith('game-1', 'ModsViewEntered', null, true),
      );
      state.gameActivationByGame = {};
      hook.unmount();
      qc.clear();
    });

    it('records CorruptIniFile warnings without showing a toast notification', async () => {
      const { toast } = await import('@/shared/ui/toast');
      const state = useAppStore.getState();
      vi.mocked(state.setDiskReconcileWarnings).mockClear();
      vi.mocked(toast.upsert).mockClear();

      const warnings = [
        {
          kind: 'CorruptIniFile' as const,
          message: '#UI\\AvatarFix: [WARNING] Corrupt INI file: fix.ini (0 KB)',
        },
      ];
      const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
      applyDiskReconcileResult(createResult({ warnings }), qc, createActiveGame());

      expect(state.setDiskReconcileWarnings).toHaveBeenCalledWith('game-1', warnings);
      expect(toast.upsert).not.toHaveBeenCalled();
      qc.clear();
    });
  });
});
