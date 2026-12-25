import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '../../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ModMergerSection } from './ModMergerSection';

const mockPreview = vi.fn();
const mockExecute = vi.fn();
const mockRollback = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    previewModMerge: (...args: unknown[]) => mockPreview(...args),
    executeModMerge: (...args: unknown[]) => mockExecute(...args),
    rollbackModMerge: (...args: unknown[]) => mockRollback(...args),
  },
}));

describe('ModMergerSection', () => {
  beforeEach(() => {
    mockPreview.mockReset();
    mockExecute.mockReset();
    mockRollback.mockReset();
  });

  it('opens merger modal, previews, executes, and rolls back a non-destructive merge', async () => {
    mockPreview.mockResolvedValue({
      output_folder: 'MergedPack',
      cycle_key: 'F8',
      variants: [],
      shared_hashes: ['deadbeef'],
      warnings: [],
      preview_ini: '[KeySwap]\n$swapvar = 0, 1',
    });
    mockExecute.mockResolvedValue({
      output_folder: 'MergedPack',
      disabled_sources: [],
      warnings: [],
    });
    mockRollback.mockResolvedValue({
      restored_sources: ['SkinA', 'SkinB'],
      removed_merged_folder: 'MergedPack',
    });

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <ModMergerSection gameId="gimi" />
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Combine mods' }));
    const dialog = within(screen.getByRole('dialog'));

    fireEvent.change(dialog.getByPlaceholderText(/One folder per line/), {
      target: { value: 'SkinA\nSkinB' },
    });
    fireEvent.change(dialog.getByPlaceholderText('New folder name'), {
      target: { value: 'MergedPack' },
    });

    fireEvent.click(dialog.getByRole('button', { name: 'Check' }));
    await waitFor(() =>
      expect(mockPreview).toHaveBeenCalledWith('gimi', ['SkinA', 'SkinB'], 'MergedPack', 'F8'),
    );
    expect(await dialog.findByText(/\$swapvar = 0, 1/)).toBeInTheDocument();

    fireEvent.click(dialog.getByRole('button', { name: 'Combine mods' }));
    await waitFor(() =>
      expect(mockExecute).toHaveBeenCalledWith(
        'gimi',
        ['SkinA', 'SkinB'],
        'MergedPack',
        'F8',
        false,
      ),
    );

    fireEvent.click(dialog.getByRole('tab', { name: 'Fix / Undo' }));
    fireEvent.click(dialog.getByRole('button', { name: 'Undo combine' }));
    await waitFor(() => expect(mockRollback).toHaveBeenCalledWith('gimi', 'MergedPack'));
  });
});
