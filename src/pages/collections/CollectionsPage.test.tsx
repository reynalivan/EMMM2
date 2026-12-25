import { fireEvent, render, screen } from '@/tests/testing/test-utils';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import CollectionsPage from './CollectionsPage';

const mocks = vi.hoisted(() => ({
  saveChangesMutateAsync: vi.fn(),
  deleteMutateAsync: vi.fn(),
  updateMutate: vi.fn(),
  restoreMutate: vi.fn(),
  clearMutate: vi.fn(),
  setSafetyFilter: vi.fn(),
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({
    activeGame: { id: 'g1', name: 'Genshin', mod_path: 'E:/Mods' },
  }),
}));

vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: Record<string, unknown>) => unknown) =>
    selector({
      safetyFilter: 'all',
      setSafetyFilter: mocks.setSafetyFilter,
    }),
}));

vi.mock('./hooks/useCollectionRuntime', () => ({
  useCollectionRuntime: () => ({
    data: {
      active_collection_id: 'c1',
      active_collection_name: 'Preset A',
      dirty: false,
      has_last_changes: false,
      corridor: 'unsafe',
      safe_mode_active: false,
      current_mods: [],
      current_objects: [],
    },
    isLoading: false,
  }),
}));

vi.mock('./hooks/useCollections', () => ({
  useCollections: () => ({
    data: [
      {
        id: 'c1',
        name: 'Preset A',
        is_safe: true,
        is_safety_classified: true,
        is_active: true,
        mod_count: 2,
        object_count: 1,
        is_locked: false,
        updated_at: '2026-01-01',
      },
    ],
    isLoading: false,
  }),
  useDeleteCollection: () => ({ mutateAsync: mocks.deleteMutateAsync, isPending: false }),
  useUpdateCollection: () => ({ mutate: mocks.updateMutate, isPending: false }),
  useSetCollectionLocked: () => ({ mutate: vi.fn(), isPending: false }),
  useReplaceCollectionModMember: () => ({ mutate: vi.fn(), isPending: false }),
  useSaveCollectionChanges: () => ({
    mutateAsync: mocks.saveChangesMutateAsync,
    isPending: false,
  }),
  useRestoreLastChanges: () => ({ mutate: mocks.restoreMutate, isPending: false }),
  useClearLastChanges: () => ({ mutate: mocks.clearMutate, isPending: false }),
}));

vi.mock('@/widgets/top-bar', () => ({
  TopBarActionsPortal: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));

vi.mock('./components/CollectionList', () => ({
  CollectionList: ({ onApply }: { onApply: (id: string, name: string) => void }) => (
    <div data-testid="collection-list">
      <button type="button" onClick={() => onApply('c1', 'Preset A')}>
        open-apply
      </button>
    </div>
  ),
}));

vi.mock('./components/CollectionPreviewPanel', () => ({
  CollectionPreviewPanel: () => <div data-testid="collection-preview" />,
}));

vi.mock('./components/SaveCollectionModal', () => ({
  SaveCollectionModal: () => null,
}));

vi.mock('./components/ApplyCollectionModal', () => ({
  ApplyCollectionModal: ({ collectionId }: { collectionId: string }) => (
    <div data-testid="apply-modal-open">{collectionId}</div>
  ),
}));

describe('CollectionsPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.saveChangesMutateAsync.mockResolvedValue(undefined);
  });

  it('renders collections workspace and opens ApplyCollectionModal on apply', () => {
    render(<CollectionsPage />);

    expect(screen.getByTestId('collection-list')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'open-apply' }));
    expect(screen.getByTestId('apply-modal-open')).toBeInTheDocument();
  });
});
