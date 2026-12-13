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
        },
        {
          object_name: 'Amber',
          object_type: 'Character',
          confidence: 'High',
          sentinel_tier: 'DrawVb',
          sentinel_count: 2,
          source_mods: ['Amber_Mod'],
          rendered_text: 'Amber\n----------\nToggle: K',
        },
      ],
      unmatched_enabled_mods: ['Keyless_Helper'],
    };
    mockGetKeyviewerPreview.mockResolvedValue(preview);

    renderPanel();
    expect(mockGetKeyviewerPreview).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'settings:hotkeys.preview.show' }));
    await waitFor(() => expect(mockGetKeyviewerPreview).toHaveBeenCalledWith('gimi'));

    expect(await screen.findByText(/GIMIv8/)).toBeInTheDocument();
    expect(screen.getByText(/settings:hotkeys\.preview\.renderer_ready/)).toBeInTheDocument();
    expect(screen.getByText(/CatalogMissing: optional warning/)).toBeInTheDocument();
    expect(screen.getByText(/Keyless_Helper/)).toBeInTheDocument();
    expect(screen.getByText(/Key: 1/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Amber' }));
    expect(screen.getByText(/Toggle: K/)).toBeInTheDocument();
    expect(screen.getByText('DrawVb')).toBeInTheDocument();
  });
});
