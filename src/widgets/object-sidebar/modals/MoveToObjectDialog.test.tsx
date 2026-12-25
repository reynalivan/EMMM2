import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactElement } from 'react';
import { describe, it, expect, vi } from 'vitest';
import { MoveToObjectDialog } from '@/features/mod-runtime';
import type { ObjectSummary } from '@/entities/game-object';

vi.unmock('@tanstack/react-query');

const listMoveTargetsForObject = vi.fn();

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({ activeGame: { id: 'g1' } }),
}));

vi.mock('../../../shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    listMoveTargetsForObject: (...args: unknown[]) => listMoveTargetsForObject(...args),
    previewRelocationBatch: vi.fn().mockResolvedValue([]),
  },
}));

function renderDialog(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(<QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>);
}

describe('MoveToObjectDialog', () => {
  const dummyObjects = [
    { id: '1', name: 'Zeta', object_type: 'Character' },
    { id: '2', name: 'Alpha', object_type: 'Character' },
  ] as ObjectSummary[];

  it('opens with the native dialog top layer', async () => {
    const descriptor = Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype, 'showModal');
    const showModal = vi.fn(function showModal(this: HTMLDialogElement) {
      this.setAttribute('open', '');
    });
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
      configurable: true,
      value: showModal,
    });

    try {
      renderDialog(
        <MoveToObjectDialog
          isOpen={true}
          onClose={vi.fn()}
          objects={dummyObjects}
          targetModPaths={['mod/path']}
          onSubmit={vi.fn()}
        />,
      );

      await waitFor(() => expect(showModal).toHaveBeenCalledTimes(1));
      expect(screen.getByRole('dialog')).toHaveProperty('open', true);
    } finally {
      if (descriptor) {
        Object.defineProperty(HTMLDialogElement.prototype, 'showModal', descriptor);
      } else {
        Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
      }
    }
  });

  it('filters objects and submits root move with keep status', async () => {
    listMoveTargetsForObject.mockReset();
    listMoveTargetsForObject.mockResolvedValue([
      {
        object_id: '2',
        object_name: 'Alpha',
        object_folder_path: 'Alpha',
        target_subpath: null,
        display_path: 'Alpha',
        depth: 0,
      },
    ]);
    const onSubmit = vi.fn();

    renderDialog(
      <MoveToObjectDialog
        isOpen={true}
        onClose={vi.fn()}
        objects={dummyObjects}
        currentObjectId="idle"
        targetModPaths={['mod/path']}
        onSubmit={onSubmit}
      />,
    );

    fireEvent.change(screen.getByPlaceholderText('Search objects...'), {
      target: { value: 'alp' },
    });
    expect(screen.queryByText('Zeta')).toBeNull();

    fireEvent.click(screen.getByText('Alpha'));
    await screen.findByText('Alpha');
    fireEvent.click(screen.getByRole('button', { name: 'Move' }));

    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('2', 'keep', null));
  });

  it('allows moving within the current object and selecting an existing subfolder', async () => {
    listMoveTargetsForObject.mockReset();
    listMoveTargetsForObject.mockResolvedValue([
      {
        object_id: '2',
        object_name: 'Alpha',
        object_folder_path: 'Alpha',
        target_subpath: null,
        display_path: 'Alpha',
        depth: 0,
      },
      {
        object_id: '2',
        object_name: 'Alpha',
        object_folder_path: 'Alpha',
        target_subpath: 'Variants',
        display_path: 'Alpha/Variants',
        depth: 1,
      },
      {
        object_id: '2',
        object_name: 'Alpha',
        object_folder_path: 'Alpha',
        target_subpath: 'Skins',
        display_path: 'Alpha/Skins',
        depth: 1,
      },
    ]);
    const onSubmit = vi.fn();

    renderDialog(
      <MoveToObjectDialog
        isOpen={true}
        onClose={vi.fn()}
        objects={dummyObjects}
        currentObjectId="2"
        targetModPaths={['mod/path']}
        onSubmit={onSubmit}
      />,
    );

    fireEvent.click(screen.getByText('Alpha'));
    await waitFor(() => expect(listMoveTargetsForObject).toHaveBeenCalledWith('g1', '2'));
    fireEvent.change(screen.getByPlaceholderText('Search locations...'), {
      target: { value: 'variants' },
    });
    expect(screen.queryByText('Alpha/Skins')).toBeNull();
    fireEvent.click(await screen.findByText('Alpha/Variants'));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Set moved mods to Disabled' }));
    fireEvent.click(screen.getByRole('button', { name: 'Move' }));

    await waitFor(() => expect(onSubmit).toHaveBeenCalledWith('2', 'disabled', 'Variants'));
    expect(screen.getByText('(Current)')).toBeInTheDocument();
  });
});
