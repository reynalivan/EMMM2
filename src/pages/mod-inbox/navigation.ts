import { commands } from '../../shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import type { ProcessedModInboxDestination } from './types';

export async function openProcessedDestinationInApp(
  destination: ProcessedModInboxDestination,
  expectedGameId?: string,
): Promise<void> {
  if (!destination.objectId) {
    throw new Error('Destination object no longer exists');
  }

  const object = await commands.getObject(destination.objectId);
  if (!object) {
    throw new Error(`Destination object no longer exists: ${destination.objectName}`);
  }

  const state = useAppStore.getState();
  if (
    (expectedGameId && state.activeGameId !== expectedGameId) ||
    (object.game_id && state.activeGameId !== object.game_id)
  ) {
    return;
  }
  state.setWorkspaceView('mods');
  state.setSelectedObjectFolderPath(object.folder_path);
  state.setGridSelection(new Set([destination.placedPath]));
}
