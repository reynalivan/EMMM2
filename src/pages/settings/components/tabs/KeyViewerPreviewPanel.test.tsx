import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { KeyViewerPreviewDto } from '@/shared/api/tauri/bindings';
import KeyViewerPreviewPanel from './KeyViewerPreviewPanel';

vi.unmock('@tanstack/react-query');

const mockGetKeyviewerPreview = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getKeyviewerPreview: (...args: unknown[]) => mockGetKeyviewerPreview(...args),
  },
}));

function renderPanel() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <KeyViewerPreviewPanel gameId="gimi" />
    </QueryClientProvider>,
  );
}

describe('KeyViewerPreviewPanel', () => {
  beforeEach(() => {
    mockGetKeyviewerPreview.mockReset();
  });

  it('fetches preview lazily when expanded and switches between generated panels', async () => {
    const preview: KeyViewerPreviewDto = {
      text_namespace: 'GIMIv8',
      renderer_available: true,
      callback_slots: ['vb0', 'ps-t0'],
      reload_binding: 'F10',
      diagnostics: ['CatalogMissing: optional warning'],
      panels: [
        {
          object_name: 'Albedo',
          object_type: 'Character',
          confidence: 'Excellent',
          sentinel_tier: 'PositionVb',
          sentinel_count: 1,
          source_mods: ['Albedo_Mod'],
          rendered_text: 'Albedo\n----------\nKey: 1',
          pages: ['Albedo\n----------\nKey: 1', 'Albedo\n----------\nKey: 2'],
          page_count: 2,
        },
        {
          object_name: 'Mistsplitter',
          object_type: 'Weapon',
          confidence: 'High',
          sentinel_tier: 'DrawVb',
          sentinel_count: 2,
          source_mods: ['Weapon_Mod'],
          rendered_text: 'Mistsplitter\n----------\nToggle: K',
          pages: ['Mistsplitter\n----------\nToggle: K'],
          page_count: 1,
        },
      ],
      unmatched_enabled_mods: ['Keyless_Helper'],
    };
    mockGetKeyviewerPreview.mockResolvedValue(preview);

    renderPanel();
    expect(mockGetKeyviewerPreview).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Preview generated overlay' }));
    await waitFor(() => expect(mockGetKeyviewerPreview).toHaveBeenCalledWith('gimi'));

    expect(await screen.findByText(/GIMIv8/)).toBeInTheDocument();
    expect(screen.getByText(/TextPrinter ready/)).toBeInTheDocument();
    expect(screen.getByText(/CatalogMissing: optional warning/)).toBeInTheDocument();
    expect(screen.getByText(/Keyless_Helper/)).toBeInTheDocument();
    expect(screen.getByText(/Key: 1/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Next page' }));
    expect(screen.getByText(/Key: 2/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Mistsplitter' }));
    expect(screen.getByText(/Toggle: K/)).toBeInTheDocument();
    expect(screen.getByText('Weapon')).toBeInTheDocument();
    expect(screen.getByText('DrawVb')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Next page' })).not.toBeInTheDocument();
  });

  it('displays cross-mod keybind conflict banner and badge on panels with conflicts', async () => {
    const preview: KeyViewerPreviewDto = {
      text_namespace: 'GIMIv8',
      renderer_available: true,
      callback_slots: ['vb0'],
      reload_binding: 'F10',
      diagnostics: [],
      panels: [
        {
          object_name: 'Furina',
          object_type: 'Character',
          confidence: 'Excellent',
          sentinel_tier: 'PositionVb',
          sentinel_count: 1,
          source_mods: ['ModA', 'ModB'],
          rendered_text: 'Furina\nKey: K [CONFLICT]',
          pages: ['Furina\nKey: K [CONFLICT]'],
          page_count: 1,
          conflicts: [
            {
              canonical_key: 'k',
              display_binding: 'K',
              entries: ['ModA: Outfit', 'ModB: Jacket'],
            },
          ],
        },
      ],
      unmatched_enabled_mods: [],
    };
    mockGetKeyviewerPreview.mockResolvedValue(preview);

    renderPanel();
    fireEvent.click(screen.getByRole('button', { name: 'Preview generated overlay' }));

    expect(await screen.findByText('Cross-mod keybind conflicts')).toBeInTheDocument();
    expect(screen.getByText('1 conflict(s)')).toBeInTheDocument();
    expect(screen.getByText('ModA: Outfit')).toBeInTheDocument();
    expect(screen.getByText('ModB: Jacket')).toBeInTheDocument();
    expect(screen.getByTestId('keyviewer-generated-preview-box').style.backgroundColor).toContain(
      '0.92',
    );
  });

  it('renders card image preview and paginates card_pages when present', async () => {
    const page1 = 'data:image/png;base64,AAAA';
    const page2 = 'data:image/png;base64,BBBB';
    const preview: KeyViewerPreviewDto = {
      text_namespace: 'GIMIv8',
      renderer_available: true,
      callback_slots: ['vb0'],
      reload_binding: 'F10',
      diagnostics: [],
      panels: [
        {
          object_name: 'Emilie',
          object_type: 'Character',
          confidence: 'Excellent',
          sentinel_tier: 'PositionVb',
          sentinel_count: 1,
          source_mods: ['emilie에밀리'],
          rendered_text: 'Emilie\n----------\nZ : Tail',
          pages: ['Emilie\n----------\nZ : Tail'],
          card_pages: [page1, page2],
          page_count: 2,
        },
      ],
      unmatched_enabled_mods: [],
    };
    mockGetKeyviewerPreview.mockResolvedValue(preview);

    renderPanel();
    fireEvent.click(screen.getByRole('button', { name: 'Preview generated overlay' }));

    const img = (await screen.findByTestId('keyviewer-card-preview-image')) as HTMLImageElement;
    expect(img.src).toBe(page1);
    expect(screen.queryByTestId('keyviewer-generated-preview-box')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Next page' }));
    expect((screen.getByTestId('keyviewer-card-preview-image') as HTMLImageElement).src).toBe(
      page2,
    );
  });
});
