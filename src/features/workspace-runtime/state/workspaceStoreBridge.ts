import { useCallback, useMemo } from 'react';
import { useShallow } from 'zustand/react/shallow';
import { selectWorkspaceRuntimeState } from './workspaceStoreSelectors';
import { useAppStore } from '@/app/store';
import type { WorkspaceRuntimeEvent } from './workspaceEvents';
import type {
  WorkspaceExplorerSelectionEffect,
  WorkspaceRuntimeState,
  WorkspaceTransitionTarget,
} from './workspaceState';

export function getWorkspaceRuntimeState(): WorkspaceRuntimeState {
  return selectWorkspaceRuntimeState(useAppStore.getState());
}

export function dispatchWorkspaceRuntimeEvent(event: WorkspaceRuntimeEvent): WorkspaceRuntimeState {
  return useAppStore.getState().dispatchWorkspaceRuntime(event);
}

export function focusWorkspaceObject(folderPath: string): void {
  dispatchWorkspaceRuntimeEvent({ type: 'OBJECT_FOCUSED', folderPath });
}

export function navigateWorkspaceExplorer(currentPath: string[], explorerSubPath?: string): void {
  dispatchWorkspaceRuntimeEvent({
    type: 'EXPLORER_NAVIGATED',
    currentPath,
    explorerSubPath,
  });
}

export function useWorkspaceRuntimeSelector<T>(selector: (state: WorkspaceRuntimeState) => T): T {
  return useAppStore((state) => selector(selectWorkspaceRuntimeState(state)));
}

export function useWorkspaceRuntime() {
  const runtimeState = useAppStore(useShallow(selectWorkspaceRuntimeState));

  const dispatch = useCallback((event: WorkspaceRuntimeEvent) => {
    return dispatchWorkspaceRuntimeEvent(event);
  }, []);

  const focusObject = useCallback((folderPath: string) => {
    dispatchWorkspaceRuntimeEvent({ type: 'OBJECT_FOCUSED', folderPath });
  }, []);

  const navigateExplorer = useCallback((currentPath: string[], explorerSubPath?: string) => {
    dispatchWorkspaceRuntimeEvent({
      type: 'EXPLORER_NAVIGATED',
      currentPath,
      explorerSubPath,
    });
  }, []);

  const selectMod = useCallback(
    (
      path: string | null,
      mobilePane?: 'sidebar' | 'grid' | 'details',
      selectionEffect?: WorkspaceExplorerSelectionEffect,
    ) => {
      return dispatchWorkspaceRuntimeEvent({
        type: 'MOD_SELECTED',
        path,
        mobilePane,
        selectionEffect,
      });
    },
    [],
  );

  const clearSelection = useCallback(
    (target: Omit<Extract<WorkspaceTransitionTarget, { kind: 'clearSelection' }>, 'kind'>) => {
      dispatchWorkspaceRuntimeEvent({
        type: 'SELECTION_CLEARED',
        ...target,
      });
    },
    [],
  );

  return useMemo(
    () => ({
      state: runtimeState,
      dispatch,
      focusObject,
      navigateExplorer,
      selectMod,
      clearSelection,
    }),
    [clearSelection, dispatch, focusObject, navigateExplorer, runtimeState, selectMod],
  );
}
