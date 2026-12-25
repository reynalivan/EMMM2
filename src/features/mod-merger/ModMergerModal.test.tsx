import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useToastStore } from '@/shared/ui/toast';
import { ModMergerModal } from './ModMergerModal';

const mockPreview = vi.fn();
const mockExecute = vi.fn();
const mockRollback = vi.fn();
const mockPreviewRepair = vi.fn();
const mockExecuteRepair = vi.fn();
const mockPublishQueryScopes = vi.fn().mockResolvedValue(undefined);
const mockPublishQueryInvalidations = vi.fn().mockResolvedValue(undefined);

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    previewModMerge: (...args: unknown[]) => mockPreview(...args),
    executeModMerge: (...args: unknown[]) => mockExecute(...args),
    rollbackModMerge: (...args: unknown[]) => mockRollback(...args),
    previewMergedAssetRepair: (...args: unknown[]) => mockPreviewRepair(...args),
    executeMergedAssetRepair: (...args: unknown[]) => mockExecuteRepair(...args),
  },
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryScopes: (...args: unknown[]) => mockPublishQueryScopes(...args),
  publishQueryInvalidations: (...args: unknown[]) => mockPublishQueryInvalidations(...args),
}));

function renderModal(props?: Partial<Parameters<typeof ModMergerModal>[0]>) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries');
  const onClose = vi.fn();
  const result = render(
    <QueryClientProvider client={queryClient}>
      <ModMergerModal open gameId="gimi" onClose={onClose} {...props} />
    </QueryClientProvider>,
  );
  return { ...result, queryClient, invalidateSpy, onClose };
}

describe('ModMergerModal', () => {
  beforeEach(() => {
    mockPreview.mockReset();
    mockExecute.mockReset();
    mockRollback.mockReset();
    mockPreviewRepair.mockReset();
    mockExecuteRepair.mockReset();
    mockPublishQueryScopes.mockClear();
    mockPublishQueryInvalidations.mockClear();
    useToastStore.setState({ toasts: [] });
  });

  it('prefills initialSources, warns on disable_sources, previews, executes, and invalidates queries', async () => {
    mockPreview.mockResolvedValue({
      output_folder: 'MergedSkins',
      cycle_key: 'F8',
      variants: [],
      shared_hashes: ['abc12345'],
      warnings: ['Shared texture hash detected'],
      preview_ini: '[KeySwap]\n$swapvar = 0, 1',
    });
    mockExecute.mockResolvedValue({
      output_folder: 'MergedSkins',
      disabled_sources: ['Char/SkinA', 'Char/SkinB'],
      warnings: [],
      deduplicated_files: 2,
      saved_bytes: 2048,
    });

    renderModal({
      initialSources: ['Char/SkinA', 'Char/SkinB'],
      defaultOutputName: 'MergedSkins',
    });

    const sourcesInput = screen.getByPlaceholderText(/One folder per line/);
    expect(sourcesInput).toHaveValue('Char/SkinA\nChar/SkinB');
    expect(screen.getByPlaceholderText('New folder name')).toHaveValue('MergedSkins');
    expect(screen.queryByRole('note')).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole('checkbox', { name: /Turn off original mods after combining/i }),
    );
    expect(screen.getByRole('note')).toBeInTheDocument();
    expect(screen.getByText(/turned off once the combined mod is ready/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Check' }));
    await waitFor(() =>
      expect(mockPreview).toHaveBeenCalledWith(
        'gimi',
        ['Char/SkinA', 'Char/SkinB'],
        'MergedSkins',
        'F8',
      ),
    );
    expect(await screen.findByText(/Shared texture hash detected/)).toBeInTheDocument();
    expect(screen.getByText(/1 shared file\(s\) will be reused/)).toBeInTheDocument();
    expect(screen.getByText('Show technical details (INI)')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Combine mods' }));
    await waitFor(() =>
      expect(mockExecute).toHaveBeenCalledWith(
        'gimi',
        ['Char/SkinA', 'Char/SkinB'],
        'MergedSkins',
        'F8',
        true,
      ),
    );

    await waitFor(() => {
      expect(mockPublishQueryScopes).toHaveBeenCalledWith(
        expect.anything(),
        ['workspaceViewModel', 'folderStructure'],
        'active',
      );
      expect(mockPublishQueryInvalidations).toHaveBeenCalledWith(
        expect.anything(),
        [['workspaceModDiagnostics', 'gimi']],
        'active',
      );
    });

    expect(
      useToastStore
        .getState()
        .toasts.some((toast) => toast.type === 'success' && /reused 2 file/i.test(toast.message)),
    ).toBe(true);
  });

  it('shows an error toast when preview fails', async () => {
    mockPreview.mockRejectedValue(new Error('Invalid source folder'));

    renderModal({
      initialSources: ['Char/SkinA', 'Char/SkinB'],
      defaultOutputName: 'MergedFail',
    });

    fireEvent.click(screen.getByRole('button', { name: 'Check' }));

    await waitFor(() => {
      const toasts = useToastStore.getState().toasts;
      expect(
        toasts.some(
          (toast) => toast.type === 'error' && /Invalid source folder/.test(toast.message),
        ),
      ).toBe(true);
    });
  });

  it('does not render when closed', () => {
    const { container } = renderModal({ open: false });
    expect(container).toBeEmptyDOMElement();
  });
});
