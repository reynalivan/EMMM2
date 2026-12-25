import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FrameDumpInspectorSection } from './FrameDumpInspectorSection';

vi.unmock('@tanstack/react-query');

const mockList = vi.fn();
const mockInspect = vi.fn();
const mockDelete = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    listFrameDumps: (...args: unknown[]) => mockList(...args),
    inspectFrameDump: (...args: unknown[]) => mockInspect(...args),
    deleteFrameDumps: (...args: unknown[]) => mockDelete(...args),
  },
}));

describe('FrameDumpInspectorSection', () => {
  beforeEach(() => {
    mockList.mockReset();
    mockInspect.mockReset();
    mockDelete.mockReset();
  });

  it('lists, inspects, and cleans FrameAnalysis dumps', async () => {
    mockList.mockResolvedValue([
      {
        name: 'FrameAnalysis-2026-12-20',
        created_unix_ms: 1700000000000,
        file_count: 10,
        size_bytes: 2048,
        is_truncated: false,
      },
    ]);
    mockInspect.mockResolvedValue({
      name: 'FrameAnalysis-2026-12-20',
      file_count: 10,
      size_bytes: 2048,
      is_truncated: false,
      hashes: [
        {
          hash: '1234abcd',
          resource_kind: 'position_vb',
          slot: 'vb0',
          file_count: 2,
          sample_file: '000001-vb0=1234abcd.buf',
          matched_object_name: 'Furina',
          matched_object_type: 'Character',
        },
      ],
      matched_objects: ['Furina (Character)'],
    });
    mockDelete.mockResolvedValue({
      deleted_names: ['FrameAnalysis-2026-12-20'],
      reclaimed_bytes: 2048,
      permanent: false,
    });

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <FrameDumpInspectorSection gameId="gimi" />
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'List Dumps' }));
    await waitFor(() => expect(mockList).toHaveBeenCalledWith('gimi'));
    expect(await screen.findByText('FrameAnalysis-2026-12-20')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Inspect' }));
    await waitFor(() =>
      expect(mockInspect).toHaveBeenCalledWith('gimi', 'FrameAnalysis-2026-12-20'),
    );
    expect(await screen.findByText(/Furina \(Character\)/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Clean' }));
    expect(mockDelete).not.toHaveBeenCalled();
    expect(await screen.findByText('Clean Frame Dump?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Clean' }));
    await waitFor(() =>
      expect(mockDelete).toHaveBeenCalledWith('gimi', ['FrameAnalysis-2026-12-20'], false),
    );
  });
});
