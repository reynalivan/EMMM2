import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ModToolingSection from './ModToolingSection';

const mockPreviewVariant = vi.fn();
const mockApplyVariant = vi.fn();
const mockRemoveVariant = vi.fn();
const mockPreviewPatch = vi.fn();
const mockApplyPatch = vi.fn();
const mockRestorePatch = vi.fn();
const mockPreviewAnim = vi.fn();
const mockApplyAnim = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    previewAutoVariant: (...args: unknown[]) => mockPreviewVariant(...args),
    applyAutoVariant: (...args: unknown[]) => mockApplyVariant(...args),
    removeAutoVariant: (...args: unknown[]) => mockRemoveVariant(...args),
    previewQuickIniPatch: (...args: unknown[]) => mockPreviewPatch(...args),
    applyQuickIniPatch: (...args: unknown[]) => mockApplyPatch(...args),
    restoreQuickIniPatch: (...args: unknown[]) => mockRestorePatch(...args),
    previewAnimationController: (...args: unknown[]) => mockPreviewAnim(...args),
    applyAnimationController: (...args: unknown[]) => mockApplyAnim(...args),
  },
}));

describe('ModToolingSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('expands, manages auto-variant rules, and previews quick patchers', async () => {
    mockPreviewVariant.mockResolvedValue({
      generated_ini: 'if $\\global\\HealthBar\\pct <= 0.5',
      missing_libraries: ['HealthBar'],
      target_file: 'emmm_auto_variant.ini',
    });
    mockPreviewPatch.mockResolvedValue({
      kind: 'outline_thickness',
      files: [{ relative_path: 'mod.ini', replacement_count: 1, sample_diff: ['- 1.0\n+ 0.5'] }],
      total_replacements: 1,
      supported: true,
      message: 'Ready to patch 1 line(s) across 1 file(s).',
    });

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <ModToolingSection gameId="gimi" folderPath="Furina/Skin" />
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Tools' }));

    // Quick Fix tab is active by default with 1 fix dropdown + 1 Preview button.
    const fixSelect = screen.getByLabelText('Fix preset');
    fireEvent.click(screen.getByRole('button', { name: 'Preview' }));
    await waitFor(() =>
      expect(mockPreviewPatch).toHaveBeenCalledWith(
        'gimi',
        'Furina/Skin',
        'outline_thickness',
        '0.5',
      ),
    );
    expect(await screen.findByText(/Ready to patch 1 line/)).toBeInTheDocument();

    fireEvent.change(fixSelect, { target: { value: 'transparency' } });
    fireEvent.click(screen.getByRole('button', { name: 'Preview' }));
    await waitFor(() =>
      expect(mockPreviewPatch).toHaveBeenCalledWith('gimi', 'Furina/Skin', 'transparency', '0.5'),
    );

    fireEvent.change(fixSelect, { target: { value: 'global_to_cn' } });
    expect(screen.getByText(/Rosaria, Amber, Jean, and Mona Global ↔ CN/)).toBeInTheDocument();

    fireEvent.change(fixSelect, { target: { value: 'legacy_hash_fix' } });
    fireEvent.click(screen.getByRole('button', { name: 'Preview' }));
    await waitFor(() =>
      expect(mockPreviewPatch).toHaveBeenCalledWith('gimi', 'Furina/Skin', 'legacy_hash_fix', null),
    );

    // Auto-Variant moved to Mods Studio and Animation tab removed.
    expect(screen.queryByRole('tab', { name: 'Auto-Variant' })).not.toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Animation' })).not.toBeInTheDocument();
  });
});
