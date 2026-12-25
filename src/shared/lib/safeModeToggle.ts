import type { QueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { publishRuntimeEvents } from './queryRefresh';

export async function toggleRuntimeSafeMode(
  queryClient: QueryClient,
  gameId: string,
): Promise<boolean> {
  const nextSafeMode = await commands.toggleSafeMode(gameId);
  await publishRuntimeEvents(queryClient, {
    events: [
      'settingsChanged',
      'runtimeStateChanged',
      'collectionsChanged',
      'folderStructureChanged',
      'conflictsChanged',
      'previewChanged',
      'dashboardChanged',
      'activeKeybindingsChanged',
    ],
    refetchType: 'active',
  });
  return nextSafeMode;
}
