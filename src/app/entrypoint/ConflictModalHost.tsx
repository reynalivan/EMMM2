import { lazy, Suspense, useMemo } from 'react';
import { useActiveGame } from '@/entities/game';
import { useConflictModalStore } from '@/features/conflict-report';
import { useActiveConflicts, useIgnoredActiveModConflictGroupKeys } from '@/features/mod-runtime';

const ConflictModal = lazy(() =>
  import('@/features/conflict-report').then((m) => ({ default: m.ConflictModal })),
);

function ConflictModalContent({
  gameId,
  focusModPath,
  onClose,
}: {
  gameId: string;
  focusModPath: string | null;
  onClose: () => void;
}) {
  const activeConflicts = useActiveConflicts();
  const ignoredGroupsQuery = useIgnoredActiveModConflictGroupKeys();

  const ignoredGroupKeys = useMemo(
    () => new Set(ignoredGroupsQuery.data ?? []),
    [ignoredGroupsQuery.data],
  );

  return (
    <Suspense fallback={null}>
      <ConflictModal
        open
        onClose={onClose}
        conflicts={activeConflicts.data ?? []}
        gameId={gameId}
        focusModPath={focusModPath}
        refreshConflicts={async () => {
          const result = await activeConflicts.refetch();
          if (result.error) throw result.error;
          return result.data ?? [];
        }}
        ignoredGroupKeys={ignoredGroupKeys}
        isIgnoredGroupsLoading={ignoredGroupsQuery.isLoading}
        ignoredGroupsError={ignoredGroupsQuery.error}
        onRetryIgnoredGroups={() => void ignoredGroupsQuery.refetch()}
      />
    </Suspense>
  );
}

export function ConflictModalHost() {
  const open = useConflictModalStore((s) => s.open);
  const focusModPath = useConflictModalStore((s) => s.focusModPath);
  const closeModal = useConflictModalStore((s) => s.closeModal);
  const { activeGame } = useActiveGame();

  if (!open || !activeGame?.id) return null;

  return (
    <ConflictModalContent gameId={activeGame.id} focusModPath={focusModPath} onClose={closeModal} />
  );
}
