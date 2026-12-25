/**
 * Tests for Dashboard component.
 * Covers: TC-33-001, TC-33-003 (Stat Cards and Empty State)
 */

import { describe, it, expect, beforeEach, vi } from 'vitest';
import { render, screen, fireEvent } from '../../tests/testing/test-utils';
import Dashboard from './Dashboard';

// Mock Tauri invoke
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

// Mock hooks
vi.mock('./hooks/useDashboardStats', () => ({
  useDashboardStats: vi.fn(),
}));

vi.mock('./hooks/useActiveKeybindings', () => ({
  sparse: (value: unknown) => value,
  useActiveKeybindings: vi.fn(),
}));

vi.mock('@/features/mod-runtime', () => ({
  useActiveConflicts: () => ({ data: [], isLoading: false }),
  useIgnoredActiveModConflictGroupKeys: () => ({ data: [] }),
}));
vi.mock('@/features/conflict-report', () => ({
  buildConflictModSetKey: (paths: string[]) => JSON.stringify([...paths].sort()),
  useDiagnosticsSummary: () => ({
    activeConflicts: { data: [], isLoading: false },
    totalAttention: 0,
  }),
}));

vi.mock('@/entities/game', async () => {
  const actual = await vi.importActual<typeof import('@/entities/game')>('@/entities/game');
  return {
    ...actual,
    requiresGameExecutable: (await import('@/entities/game/api/launchConfiguredGame'))
      .requiresGameExecutable,
    launchConfiguredGame: vi.fn(),
    useActiveGame: () => ({
      activeGame: {
        id: 'g-1',
        name: 'GIMI',
        game_type: 'GIMI',
        mod_path: 'E:/Mods',
        game_exe: 'E:/Game/Genshin.exe',
        loader_exe: null,
        launch_args: null,
        category: null,
        warnings: [],
      },
    }),
  };
});

import { useDashboardStats } from './hooks/useDashboardStats';
import { useActiveKeybindings } from './hooks/useActiveKeybindings';

const mockFullStats = {
  stats: {
    total_mods: 42,
    enabled_mods: 30,
    disabled_mods: 12,
    favorite_mods: 6,
    total_games: 2,
    total_collections: 3,
    pinned_objects: 4,
  },
  duplicate_waste_bytes: 0,
  category_distribution: [
    { category: 'Character', count: 25 },
    { category: 'Weapon', count: 10 },
    { category: 'UI', count: 7 },
  ],
  recent_mods: [
    {
      id: 'mod-1',
      game_id: 'g-1',
      name: 'Hu Tao Quantum Mod',
      game_name: 'GIMI',
      object_name: 'Character',
      folder_path: 'Character/Hu Tao Quantum Mod',
      indexed_at: '2026-05-13T00:00:00',
    },
  ],
  object_mod_counts: [],
};

describe('Dashboard - TC-33', () => {
  beforeEach(() => {
    vi.clearAllMocks();

    vi.mocked(useActiveKeybindings).mockReturnValue({
      keybindings: [],
      isLoading: false,
      isError: false,
    });
  });

  describe('TC-33-001: Loading State', () => {
    it('shows skeleton UI while loading', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: undefined,
        isLoading: true,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      const status = screen.getByRole('status', { name: 'Loading dashboard' });
      expect(status).toHaveAttribute('aria-busy', 'true');
      expect(status.querySelectorAll('.skeleton').length).toBeGreaterThanOrEqual(8);
      expect(document.querySelector('.loading-spinner')).not.toBeInTheDocument();
    });
  });

  describe('TC-33-002: Error State', () => {
    it('shows error alert and retry button when data fails to load', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: undefined,
        isLoading: false,
        isError: true,
        error: new Error('Network error'),
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText(/failed to load dashboard data/i)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
    });

    it('calls refresh when Retry is clicked', () => {
      const mockRefresh = vi.fn();
      vi.mocked(useDashboardStats).mockReturnValue({
        data: undefined,
        isLoading: false,
        isError: true,
        error: new Error('Network error'),
        refresh: mockRefresh,
      });

      render(<Dashboard />);

      fireEvent.click(screen.getByRole('button', { name: /retry/i }));
      expect(mockRefresh).toHaveBeenCalledTimes(1);
    });
  });

  describe('TC-33-003: Empty State (No Games)', () => {
    it('shows welcome empty state when total_games is 0', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: {
          ...mockFullStats,
          stats: { ...mockFullStats.stats, total_games: 0 },
        },
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText(/Welcome to EMMM/i)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /Add Your First Game/i })).toBeInTheDocument();
    });
  });

  describe('TC-33-004: Stat Cards Rendering', () => {
    beforeEach(() => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });
    });

    it('does not render a second refresh action beside the global disk sync', () => {
      render(<Dashboard />);

      expect(screen.queryByRole('button', { name: /^refresh$/i })).not.toBeInTheDocument();
    });

    it('groups the dashboard entrance by scan priority', () => {
      const { container } = render(<Dashboard />);

      expect(container.querySelector('.dashboard-entrance')).toBeInTheDocument();
      expect(container.querySelector('.dashboard-entrance__scope')).toBeInTheDocument();
      expect(container.querySelector('.dashboard-entrance__actions')).toBeInTheDocument();
      expect(container.querySelector('.dashboard-entrance__content')).toBeInTheDocument();
    });

    it('renders Mod Library and Mod Status statistics correctly', () => {
      render(<Dashboard />);

      expect(screen.getByRole('region', { name: 'Mod Library' })).toBeInTheDocument();
      expect(screen.getByText('Mod status')).toBeInTheDocument();
      expect(screen.getByText('Enabled')).toBeInTheDocument();
      expect(screen.getByText('30')).toBeInTheDocument();
      expect(screen.getByText('Disabled')).toBeInTheDocument();
      expect(screen.getByText('12')).toBeInTheDocument();
    });

    it('renders Favorite mods and Pinned objects in Mod Status', () => {
      render(<Dashboard />);

      expect(screen.getByText('Favorite mods')).toBeInTheDocument();
      expect(screen.getByText('Pinned objects')).toBeInTheDocument();
    });

    it('does not render a storage-size stat tile', () => {
      render(<Dashboard />);

      expect(screen.queryByText('Storage')).not.toBeInTheDocument();
      expect(screen.queryByText('1 GB')).not.toBeInTheDocument();
    });

    it('renders Collections stat tile', () => {
      render(<Dashboard />);

      // Collections appears in both the quick-action bar and stat tile
      const collectionsElements = screen.getAllByText('Collections');
      expect(collectionsElements.length).toBeGreaterThanOrEqual(1);
      expect(screen.getByText('3')).toBeInTheDocument();
    });
  });

  describe('TC-33-005: Storage Optimizer Summary', () => {
    it('shows duplicate data in the Storage Optimizer tile', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: { ...mockFullStats, duplicate_waste_bytes: 524288000 }, // 500 MB
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByRole('button', { name: /Potential space recovery/i })).toBeInTheDocument();
      expect(screen.getByText(/500 MB/i)).toBeInTheDocument();
    });

    it('keeps the optimizer available when no duplicate data is reported', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats, // duplicate_waste_bytes: 0
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByRole('button', { name: /Potential space recovery/i })).toBeInTheDocument();
      expect(screen.getByText(/Checking…/i)).toBeInTheDocument();
    });
  });

  describe('TC-33-007: Active Keybindings Widget', () => {
    it('shows only the keybinding skeleton while the rest of Home stays usable', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });
      vi.mocked(useActiveKeybindings).mockReturnValue({
        keybindings: [],
        isLoading: true,
        isError: false,
      });
      render(<Dashboard />);
      const skeleton = screen.getByRole('status', { name: 'Loading active key mappings' });
      expect(skeleton).toHaveAttribute('aria-busy', 'true');
      expect(skeleton.querySelectorAll('.skeleton')).toHaveLength(6);
      expect(screen.getByText('Hu Tao Quantum Mod')).toBeInTheDocument();
      expect(screen.getByRole('region', { name: 'Mod Library' })).toBeInTheDocument();
      expect(screen.queryByText('Play games')).not.toBeInTheDocument();
    });

    it('shows keybinding failure without hiding other Home cards', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });
      vi.mocked(useActiveKeybindings).mockReturnValue({
        keybindings: [],
        isLoading: false,
        isError: true,
      });
      render(<Dashboard />);
      expect(
        screen.getByText(
          'Key mappings are unavailable. Retry indexing or return to Home to try again.',
        ),
      ).toBeInTheDocument();
      expect(screen.queryByRole('status')).not.toBeInTheDocument();
      expect(screen.getByText('Hu Tao Quantum Mod')).toBeInTheDocument();
    });

    it('shows keybinding table when keybindings exist', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      vi.mocked(useActiveKeybindings).mockReturnValue({
        keybindings: [
          {
            mod_name: 'Hu Tao Mod',
            folder_path: 'Character/Hu Tao Mod',
            object_type: 'Character',
            matched_alias_name: 'Hu Tao',
            section_name: '[Key1]',
            key: 'F1',
            back: 'F2',
            control_kind: 'key_toggle',
            value_summary: '0, 1',
          },
        ],
        isLoading: false,
        isError: false,
      });

      render(<Dashboard />);

      const mobileCards = screen.getByTestId('active-keybindings-mobile-cards');
      const table = screen.getByRole('table');
      expect(screen.getByText('Key Mappings')).toBeInTheDocument();
      expect(screen.getAllByText('Hu Tao Mod')).toHaveLength(2);
      expect(screen.getAllByText('Hu Tao')).toHaveLength(2);
      expect(table).toHaveTextContent('Character');
      expect(mobileCards).toHaveTextContent('Character');
      expect(screen.getAllByText('F1')).toHaveLength(2);
      expect(screen.getAllByText('F2')).toHaveLength(2);
      expect(screen.queryByText('Key toggle')).not.toBeInTheDocument();
      expect(screen.queryByText('0, 1')).not.toBeInTheDocument();
      expect(table.querySelectorAll('thead th')).toHaveLength(2);
      expect(mobileCards).toHaveClass('sm:hidden');
      expect(table.parentElement).toHaveClass('hidden', 'sm:block');
    });

    it('shows empty keybinding message when no keybindings found', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      vi.mocked(useActiveKeybindings).mockReturnValue({
        keybindings: [],
        isLoading: false,
        isError: false,
      });

      render(<Dashboard />);

      expect(screen.getByText(/no keybindings found in enabled mods/i)).toBeInTheDocument();
    });
  });

  describe('TC-33-008: Recently Added', () => {
    it('shows recently added mods list', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText('Hu Tao Quantum Mod')).toBeInTheDocument();
    });

    it('shows empty message when no recent mods', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: { ...mockFullStats, recent_mods: [] },
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText(/no mods indexed yet/i)).toBeInTheDocument();
    });
  });

  describe('TC-33-009: Chart Rendering', () => {
    it('renders category distribution chart when data exists', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText('Category Distribution')).toBeInTheDocument();
      expect(screen.getByTestId('pie-chart')).toBeInTheDocument();
    });

    it('renders mod status statistics when data exists', () => {
      vi.mocked(useDashboardStats).mockReturnValue({
        data: mockFullStats,
        isLoading: false,
        isError: false,
        error: null,
        refresh: vi.fn(),
      });

      render(<Dashboard />);

      expect(screen.getByText('Mod status')).toBeInTheDocument();
      expect(screen.getByText('Enabled share')).toBeInTheDocument();
      expect(screen.getByRole('progressbar', { name: 'Enabled share' })).toHaveAttribute(
        'aria-valuenow',
        '71',
      );
    });
  });
});
