import { act, fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import type { ComponentProps, HTMLAttributes } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TopBar } from './index';

const mockSetWorkspaceView = vi.fn();
const mockSetSettingsTab = vi.fn();
const mockSetAppMenuOpen = vi.fn();
let workspaceView = 'dashboard';
let activeGame: { id: string; game_exe?: string | null; launch_mode?: string } | null = null;
let runtimeSyncByGame: Record<string, Record<string, unknown>> = {};
const { mockRetryRuntimeSync } = vi.hoisted(() => ({ mockRetryRuntimeSync: vi.fn() }));

vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: Record<string, unknown>) => unknown) =>
    selector({
      workspaceView,
      previousWorkspaceView: 'mods',
      setWorkspaceView: mockSetWorkspaceView,
      setSettingsTab: mockSetSettingsTab,
      isAppMenuOpen: false,
      setAppMenuOpen: mockSetAppMenuOpen,
      safetyFilter: 'all',
      setSafetyFilter: vi.fn(),
      autoCloseLauncher: false,
      runtimeSyncByGame,
    }),
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({ activeGame }),
  useRunningGameIds: () => ({
    runningGameIds: new Set<string>(),
    isGameRunning: () => false,
    isLoading: false,
  }),
  useVanillaLaunchState: () => ({
    vanillaState: null,
    isRestoring: false,
    restoreMods: vi.fn(),
  }),
  requiresGameExecutable: (game: { game_exe?: string | null; launch_mode?: string }) =>
    game.launch_mode !== 'xxmi_managed' && !game.game_exe?.trim(),
  shouldSkipAutoCloseAfterLaunch: () => false,
}));
vi.mock('@/features/mod-runtime', () => ({
  useActiveConflicts: () => ({ data: [] }),
  useIgnoredActiveModConflictGroupKeys: () => ({ data: [] }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    launchGame: vi.fn(),
    retryRuntimeSync: mockRetryRuntimeSync,
    getOnboardingIndexingBackgroundStatus: vi.fn().mockResolvedValue([]),
  },
}));
vi.mock('@/features/history', () => ({
  HISTORY_ENABLED_VIEWS: new Set([
    'dashboard',
    'mods',
    'mod-inbox',
    'collections',
    'diagnostics',
    'settings',
  ]),
  HistoryQuickPopover: ({ open }: { open: boolean }) =>
    open ? <div data-testid="history-quick-popover" /> : null,
}));
vi.mock('./GameSelector', () => ({ default: () => null }));
vi.mock('./ContextControls', () => ({ default: () => null }));
vi.mock('./GlobalActions', () => ({ default: () => null }));
vi.mock('@/shared/ui/liquid', () => ({
  LiquidSurface: ({
    children,
    className,
    liquidRole: _liquidRole,
    contentClassName: _contentClassName,
    ...props
  }: HTMLAttributes<HTMLDivElement> & { liquidRole?: string; contentClassName?: string }) => (
    <div className={className} {...props}>
      {children}
    </div>
  ),
}));

async function renderTopBar(props: ComponentProps<typeof TopBar> = {}) {
  let view!: ReturnType<typeof render>;
  await act(async () => {
    view = render(<TopBar {...props} />);
  });
  return view;
}

describe('TopBar app menu', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    workspaceView = 'dashboard';
    activeGame = null;
    runtimeSyncByGame = {};
    mockSetSettingsTab.mockReset();
  });

  it('navigates to Mod Inbox from the app menu', async () => {
    await renderTopBar();

    fireEvent.click(screen.getByTitle('App Menu'));
    fireEvent.click(screen.getByTestId('nav-mod-inbox'));

    expect(mockSetWorkspaceView).toHaveBeenCalledWith('mod-inbox');
  });

  it('includes Discover and Downloads in the dashboard action order', async () => {
    await renderTopBar();

    fireEvent.click(screen.getByTitle('App Menu'));

    const itemIds = screen
      .getAllByRole('button')
      .map((button) => button.getAttribute('data-testid'))
      .filter((id): id is string => id !== null && id.startsWith('nav-'));

    expect(itemIds).toEqual([
      'nav-dashboard',
      'nav-mods',
      'nav-mod-inbox',
      'nav-collections',
      'nav-discover',
      'nav-browser',
      'nav-downloads',
      'nav-diagnostics',
      'nav-storage-optimizer',
      'nav-settings',
    ]);
  });

  it('shows the History popover button on dashboard, mods, mod-inbox, collections, diagnostics, and settings', async () => {
    activeGame = { id: 'game-1' };
    workspaceView = 'dashboard';
    const { rerender } = await renderTopBar();
    expect(screen.getByTestId('topbar-history-btn')).toBeInTheDocument();

    workspaceView = 'mods';
    await act(async () => {
      rerender(<TopBar />);
    });
    const trigger = screen.getByTestId('topbar-history-btn');
    expect(trigger).toBeInTheDocument();
    fireEvent.click(trigger);
    expect(screen.getByTestId('history-quick-popover')).toBeInTheDocument();

    workspaceView = 'mod-inbox';
    await act(async () => {
      rerender(<TopBar />);
    });
    expect(screen.getByTestId('topbar-history-btn')).toBeInTheDocument();
    expect(screen.queryByTestId('history-quick-popover')).not.toBeInTheDocument();

    workspaceView = 'settings';
    await act(async () => {
      rerender(<TopBar />);
    });
    expect(screen.getByTestId('topbar-history-btn')).toBeInTheDocument();

    workspaceView = 'history';
    await act(async () => {
      rerender(<TopBar />);
    });
    expect(screen.queryByTestId('topbar-history-btn')).not.toBeInTheDocument();
  });

  it('shows a back-to-dashboard button outside Home and removes keybinds from app menu', async () => {
    workspaceView = 'mods';
    await renderTopBar();

    const backButton = screen.getByTestId('topbar-back-home');
    expect(backButton).toBeInTheDocument();
    fireEvent.click(backButton);
    expect(mockSetWorkspaceView).toHaveBeenCalledWith('dashboard');

    fireEvent.click(screen.getByTitle('App Menu'));
    expect(screen.getByTestId('app-menu-overlay')).toHaveClass('app-menu-overlay');
    expect(screen.queryByTestId('action-keysheet')).not.toBeInTheDocument();
  });

  it('renders the app menu outside the topbar clipping surface', async () => {
    await renderTopBar();

    fireEvent.click(screen.getByTitle('App Menu'));

    const overlay = screen.getByTestId('app-menu-overlay');
    expect(overlay.parentElement?.parentElement).toBe(document.body);
    expect(overlay.parentElement).toHaveClass('fixed');
  });

  it('publishes the app-menu state while the menu is open', async () => {
    await renderTopBar();

    fireEvent.click(screen.getByTitle('App Menu'));
    expect(mockSetAppMenuOpen).toHaveBeenCalledWith(true);

    fireEvent.click(screen.getByTitle('App Menu'));
    expect(mockSetAppMenuOpen).toHaveBeenCalledWith(false);
  });

  it('renders topbar-actions-portal before History and WindowControls so window controls stay rightmost', async () => {
    activeGame = { id: 'game-1' };
    workspaceView = 'mod-inbox';
    await renderTopBar();

    const portal = document.getElementById('topbar-actions-portal');
    const historyBtn = screen.getByTestId('topbar-history-btn');
    expect(portal).not.toBeNull();
    expect(portal?.parentElement?.firstElementChild).toBe(portal);
    expect(
      portal!.compareDocumentPosition(historyBtn) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it('lets empty space across topbar sections pass through to the Tauri drag region', async () => {
    activeGame = { id: 'game-1' };
    workspaceView = 'mods';
    await renderTopBar();

    expect(screen.getByTestId('topbar-drag-region')).toHaveAttribute('data-tauri-drag-region');
    expect(screen.getByTestId('topbar-left')).toHaveClass('pointer-events-none');
    expect(screen.getByTestId('topbar-center')).toHaveClass('pointer-events-none');
    expect(screen.getByTestId('topbar-right')).toHaveClass('pointer-events-none');
    expect(document.getElementById('topbar-actions-portal')).toHaveClass('pointer-events-none');
    expect(screen.getByTestId('topbar-history-btn')).toHaveClass('pointer-events-auto');
  });

  it('shows collection controls paired with safety filter on the left only in Mods Manager', async () => {
    const contextControls = <span>Collection controls</span>;
    const { rerender } = await renderTopBar({ contextControls });

    expect(screen.queryByText('Collection controls')).not.toBeInTheDocument();

    workspaceView = 'mods';
    rerender(<TopBar contextControls={contextControls} />);

    expect(screen.getByText('Collection controls')).toBeInTheDocument();
    expect(screen.getByTestId('topbar-center')).toHaveClass(
      'md:absolute',
      'md:left-1/2',
      'md:-translate-x-1/2',
    );
    expect(screen.getByRole('button', { name: /Mod safety filter/i })).toBeInTheDocument();
  });

  it('uses the top bar title for Discover and Web Browser', async () => {
    workspaceView = 'discover';
    await renderTopBar();

    expect(screen.getByText('Discover')).toBeInTheDocument();

    workspaceView = 'browser';
    await renderTopBar();

    expect(screen.getByText('Web Browser')).toBeInTheDocument();
  });

  it('requeues a failed runtime sync without blocking navigation', async () => {
    workspaceView = 'mods';
    activeGame = { id: 'game-1' };
    runtimeSyncByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 4,
        phase: 'failed',
        cause: 'effective_mods_changed',
        message: 'injected publication failure',
      },
    };
    mockRetryRuntimeSync.mockResolvedValue(5);
    await renderTopBar();

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    });

    await waitFor(() => expect(mockRetryRuntimeSync).toHaveBeenCalledWith('game-1'));
    expect(screen.getByTestId('topbar-center')).toBeInTheDocument();
  });

  it('does not expose the internal focus validation message for a manual reload', async () => {
    activeGame = { id: 'game-1' };
    runtimeSyncByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 4,
        phase: 'needs_manual_reload',
        cause: 'game_activated',
        message: 'Validation error: NeedsManualReload: active game is not focused',
      },
    };

    await renderTopBar();

    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByText(/NeedsManualReload/)).not.toBeInTheDocument();
  });

  it('does not display a manual reload hint when the executable is omitted', async () => {
    activeGame = { id: 'game-1', game_exe: null };
    runtimeSyncByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 4,
        phase: 'needs_manual_reload',
        cause: 'effective_mods_changed',
        reload_binding: 'Ctrl+F11',
      },
    };
    await renderTopBar();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Retry' })).not.toBeInTheDocument();
    expect(mockRetryRuntimeSync).not.toHaveBeenCalled();
  });

  it('does not display reload hints for a configured executable or a sent reload', async () => {
    activeGame = { id: 'game-1', game_exe: 'C:/Fixture/Game.exe' };
    runtimeSyncByGame = {
      'game-1': {
        game_id: 'game-1',
        generation: 4,
        phase: 'needs_manual_reload',
        cause: 'effective_mods_changed',
        reload_binding: 'F10',
      },
    };
    const { rerender } = await renderTopBar();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    runtimeSyncByGame['game-1'] = {
      game_id: 'game-1',
      generation: 5,
      phase: 'succeeded',
      reload_status: 'sent',
    };
    rerender(<TopBar />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('does not render Quick Play inside the app menu dropdown', async () => {
    workspaceView = 'collections';
    activeGame = { id: 'game-1', game_exe: null, launch_mode: 'standalone' };
    await renderTopBar();

    fireEvent.click(screen.getByTitle('App Menu'));
    expect(screen.queryByRole('button', { name: 'Quick Play' })).not.toBeInTheDocument();
  });
});
