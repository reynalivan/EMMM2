import React from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import type { WorkspaceSwitchResult } from '@/entities/workspace';
import { useWorkspaceSwitchDialogResolvers } from './useWorkspaceSwitchDialogResolvers';
import {
  discardGameSwitchRecords,
  folderPathPendingKey,
  switchRecords,
} from './switchPendingState';
import { primeWorkspaceRootEpoch } from './workspaceSwitchOps';

const executeWorkspaceSwitch = vi.fn();
const getWorkspaceSwitchSnapshot = vi.fn();
const admitWorkspaceSwitchIntent = vi.fn().mockResolvedValue(true);
const warningToast = vi.spyOn(toast, 'warning').mockReturnValue('warning-id');

vi.mock('../../../shared/api/tauri/bindings', () => ({
  commands: {
    executeWorkspaceSwitch: (...args: unknown[]) => executeWorkspaceSwitch(...args),
    getWorkspaceSwitchSnapshot: (...args: unknown[]) => getWorkspaceSwitchSnapshot(...args),
    admitWorkspaceSwitchIntent: (...args: unknown[]) => admitWorkspaceSwitchIntent(...args),
  },
}));

vi.mock('../../../shared/lib/committedMutationWarning', () => ({
  notifyCommittedMutationSyncWarning: vi.fn(),
}));

function wrapper({ children }: { children: React.ReactNode }) {
  return React.createElement(
    QueryClientProvider,
    { client: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
    children,
  );
}

describe('useWorkspaceSwitchDialogResolvers', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    discardGameSwitchRecords('game-1');
    useAppStore.setState({
      activeGameId: 'game-1',
      gameActivationByGame: {
        'game-1': {
          game_id: 'game-1',
          generation: 1,
          phase: 'ready',
          reconcile_revision: 1,
          runtime_sync_generation: null,
          error: null,
        },
      },
      workspaceDialogState: { kind: 'none' },
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    discardGameSwitchRecords('game-1');
  });

  it('assigns record.revision and resets stale sync flags so dialog-resolved switches deliver repair warnings', async () => {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const epoch = 'dialog-repair-epoch';
    getWorkspaceSwitchSnapshot.mockResolvedValue({
      game_id: 'game-1',
      source_epoch: epoch,
      projected_revision: 0,
      projection_repair_reason: 'Folder ownership needs repair',
    });
    const resultPayload: WorkspaceSwitchResult = {
      status: 'applied',
      primary_path: 'E:/Mods/A',
      changed_folder_paths: [],
      changed_object_ids: [],
      duplicates: [],
      parent_enable_requirement: null,
      impact: {
        rewrites: [],
        changed_object_ids: [],
        changed_folder_paths: [],
        refresh_scopes: [],
        warnings: [],
      },
      sync_warning: null,
      runtime_sync_generation: null,
      disk_revision: 7,
      source_epoch: epoch,
    };
    executeWorkspaceSwitch.mockResolvedValue(resultPayload);

    const pendingKey = folderPathPendingKey('game-1', 'E:/Mods/DISABLED A', 'physical-a');
    switchRecords.set(pendingKey, {
      physicalIdentity: 'physical-a',
      pending: false,
      aliases: new Set(),
      syncError: new Error('stale sync error'),
      syncRefreshPaused: true,
    });

    const { result } = renderHook(
      () =>
        useWorkspaceSwitchDialogResolvers({
          activeGameId: 'game-1',
          activationBlocksMutations: false,
          queryClient,
        }),
      { wrapper },
    );

    await act(async () => {
      await primeWorkspaceRootEpoch('game-1');
      await result.current.resolveDuplicateForceEnable({
        path: 'E:/Mods/DISABLED A',
        filesystem_identity: 'physical-a',
      });
      await vi.advanceTimersByTimeAsync(1);
    });

    const record = switchRecords.get(pendingKey);
    expect(record?.revision).toBeTypeOf('number');
    expect(record?.syncRefreshPaused).toBeUndefined();
    expect(record?.syncError).toBeInstanceOf(Error);
    expect(warningToast).toHaveBeenCalledTimes(1);
  });
});
