import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { ModComponentsPanel } from './ModComponentsPanel';

const mockAnalyze = vi.fn();
const mockRekey = vi.fn();
const mockAddToast = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    analyzeModComponentsCmd: (...args: unknown[]) => mockAnalyze(...args),
    rekeyCycleVarCmd: (...args: unknown[]) => mockRekey(...args),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector: (state: { addToast: typeof mockAddToast }) => unknown) =>
    selector({ addToast: mockAddToast }),
}));

describe('ModComponentsPanel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('shows friendly part names, hides hash jargon, and submits auto-prefixed option rekey', async () => {
    mockAnalyze.mockResolvedValue({
      components: [
        {
          rel_path: 'Weapon/Sword.ini',
          name: 'Sword.ini',
          enabled: true,
          is_backup: false,
          group_id: 'g1',
          hashes: ['12345678'],
          size_bytes: 128,
        },
        {
          rel_path: 'Weapon/DISABLED_Axe_Alt.ini',
          name: 'DISABLED_Axe_Alt.ini',
          enabled: false,
          is_backup: false,
          group_id: 'g1',
          hashes: ['12345678'],
          size_bytes: 128,
        },
      ],
      groups: [
        {
          id: 'g1',
          label: 'Weapon',
          files: ['Weapon/Sword.ini', 'Weapon/DISABLED_Axe_Alt.ini'],
          active_file: 'Weapon/Sword.ini',
          hash_count: 1,
        },
      ],
    });
    mockRekey.mockResolvedValue({
      var_name: '$swap',
      old_key: 'ctrl q',
      new_key: 'VK_XBUTTON1',
      changed_files: ['mod.ini'],
      skipped_already_set: false,
    });

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <ModComponentsPanel gameId="gimi" folderPath="Furina/Skin" />
      </QueryClientProvider>,
    );

    expect(await screen.findByText('Part options')).toBeInTheDocument();
    expect(screen.getByText('Weapon')).toBeInTheDocument();
    expect(screen.getByText('Sword')).toBeInTheDocument();
    expect(screen.getByText('Axe Alt')).toBeInTheDocument();
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.getByText('Off')).toBeInTheDocument();
    expect(screen.queryByText('1h')).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('Option name'), { target: { value: 'swap' } });
    fireEvent.change(screen.getByLabelText('New key'), { target: { value: 'mouse4' } });
    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));

    await waitFor(() =>
      expect(mockRekey).toHaveBeenCalledWith('gimi', 'Furina/Skin', '$swap', 'mouse4'),
    );
    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith(
        'success',
        'Key updated: ctrl q → VK_XBUTTON1. Press F10 in game to reload.',
      ),
    );
  });

  it('hides part options section when no overlapping parts exist', async () => {
    mockAnalyze.mockResolvedValue({ components: [], groups: [] });

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <ModComponentsPanel gameId="gimi" folderPath="Furina/Skin" />
      </QueryClientProvider>,
    );

    await waitFor(() => expect(mockAnalyze).toHaveBeenCalled());
    expect(screen.queryByText('Part options')).not.toBeInTheDocument();
    expect(screen.getByText('Change mod hotkey')).toBeInTheDocument();
  });
});
