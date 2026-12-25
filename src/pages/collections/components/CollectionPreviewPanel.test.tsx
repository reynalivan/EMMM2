import { fireEvent, render, screen } from '../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CollectionPreview } from '@/entities/collection';
import { CollectionPreviewPanel } from './CollectionPreviewPanel';

const mockUseCollectionPreview = vi.fn();

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (key: string, fallback?: string | { count: number }) =>
      typeof fallback === 'string' ? fallback : key,
  }),
}));

vi.mock('../hooks/useCollections', () => ({
  useCollectionPreview: (...args: unknown[]) => mockUseCollectionPreview(...args),
}));

vi.mock('./CollectionTreeView', () => ({
  CollectionTreeView: () => null,
}));

vi.mock('../../../shared/lib/runtimeLabels', () => ({
  useRuntimeLabels: () => ({ currentChanges: 'Current changes' }),
  getCollectionDisplayName: ({ name, isUnsaved }: { name: string | null; isUnsaved: boolean }) =>
    isUnsaved || !name ? 'Current changes' : name,
}));

function createPreview(): CollectionPreview {
  return {
    collection: {
      id: 'collection-1',
      name: 'Named collection',
      is_safe: true,
      is_safety_classified: true,
      is_active: false,
      signature: null,
      updated_at: '2026-08-28T00:00:00Z',
      mod_count: 1,
    },
    tree_nodes: [],
    projected_state: {
      object_states: [],
      active_roots: [],
      summary: {
        object_count: 0,
        enabled_object_count: 0,
        active_root_count: 1,
        missing_root_count: 0,
      },
    },
  };
}

describe('CollectionPreviewPanel', () => {
  beforeEach(() => {
    mockUseCollectionPreview.mockReturnValue({
      isLoading: false,
      data: createPreview(),
    });
  });

  it('uses the stored collection name', () => {
    render(
      <CollectionPreviewPanel
        source={{ kind: 'stored_collection', collectionId: 'collection-1' }}
        gameId="game-1"
        runtimeSnapshot={undefined}
      />,
    );

    expect(screen.getByText('Named collection')).toBeInTheDocument();
    expect(screen.queryByText('Current changes')).not.toBeInTheDocument();
  });

  it('shows preview failures with a retry action', () => {
    mockUseCollectionPreview.mockReturnValue({
      isLoading: false,
      isError: true,
      error: new Error('Disk projection unavailable'),
      data: undefined,
      refetch: vi.fn(),
    });
    render(
      <CollectionPreviewPanel
        source={{ kind: 'stored_collection', collectionId: 'collection-1' }}
        gameId="game-1"
        runtimeSnapshot={undefined}
      />,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Disk projection unavailable');
    expect(screen.getByRole('button', { name: 'common:actions.retry' })).toBeInTheDocument();
  });

  it('exposes INI & Keys menu to update collection SwapLock policy', () => {
    const onChangeSwapLockMode = vi.fn();
    render(
      <CollectionPreviewPanel
        source={{ kind: 'stored_collection', collectionId: 'collection-1' }}
        gameId="game-1"
        runtimeSnapshot={undefined}
        onChangeSwapLockMode={onChangeSwapLockMode}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Variants & Keys|ini_keys_menu/i }));
    const select = screen.getByLabelText('Auto-SwapLock on Apply');
    fireEvent.change(select, { target: { value: 'lock_gameplay' } });
    expect(onChangeSwapLockMode).toHaveBeenCalledWith('collection-1', 'lock_gameplay');
  });
});
