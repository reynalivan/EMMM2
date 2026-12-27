import { lazy, Suspense } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { invalidateMod3dSceneCache } from '@/features/mod-3d-viewer/@x/mod-studio';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { useModStudioModalStore } from './store';

const ModStudioModal = lazy(() =>
  import('./ModStudioModal').then((m) => ({ default: m.ModStudioModal })),
);
const BulkModStudioModal = lazy(() =>
  import('./BulkModStudioModal').then((m) => ({ default: m.BulkModStudioModal })),
);

function notifyStudioMutated(
  queryClient: ReturnType<typeof useQueryClient>,
  gameId: string,
  folderPath: string,
) {
  invalidateMod3dSceneCache(gameId, folderPath);
  void publishQueryScopes(queryClient, ['previewDetails'], 'active');
  void publishQueryInvalidations(
    queryClient,
    [
      ['mod-3d'],
      ['glossy-skin-status', gameId, folderPath],
      ['body-shape-status', gameId, folderPath],
    ],
    'active',
  );
  window.dispatchEvent(
    new CustomEvent('emmm:glossy-skin-mutated', {
      detail: { gameId, folderPath },
    }),
  );
}

export function ModStudioModalHost() {
  const target = useModStudioModalStore((s) => s.target);
  const bulkTargets = useModStudioModalStore((s) => s.bulkTargets);
  const close = useModStudioModalStore((s) => s.close);
  const closeBulk = useModStudioModalStore((s) => s.closeBulk);
  const queryClient = useQueryClient();

  return (
    <Suspense fallback={null}>
      {target && (
        <ModStudioModal
          key={`${target.gameId}::${target.folderPath}`}
          open
          gameId={target.gameId}
          folderPath={target.folderPath}
          folderName={target.folderName}
          onClose={close}
          onMutated={() => notifyStudioMutated(queryClient, target.gameId, target.folderPath)}
        />
      )}
      {bulkTargets && bulkTargets.length > 0 && (
        <BulkModStudioModal
          targets={bulkTargets}
          onClose={closeBulk}
          onMutated={(gameId, folderPath) => notifyStudioMutated(queryClient, gameId, folderPath)}
        />
      )}
    </Suspense>
  );
}
