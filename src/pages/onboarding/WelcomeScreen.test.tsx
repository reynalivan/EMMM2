import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import WelcomeScreen from './WelcomeScreen';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { listen } from '@tauri-apps/api/event';
import { GameType, type GameConfig } from '@/entities/game';
import { createElement, type ReactNode } from 'react';

function mockMotionElement(tag: string) {
  return ({
    children,
    layout: _layout,
    whileHover: _whileHover,
    whileTap: _whileTap,
    onHoverStart: _onHoverStart,
    onHoverEnd: _onHoverEnd,
    ...props
  }: { children?: ReactNode } & Record<string, unknown>) => createElement(tag, props, children);
}

vi.mock('motion/react', async (importOriginal) => ({
  ...(await importOriginal<typeof import('motion/react')>()),
  motion: {
    div: mockMotionElement('div'),
    button: mockMotionElement('button'),
    label: mockMotionElement('label'),
    span: mockMotionElement('span'),
  },
}));

// Mock Tauri dependencies
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => undefined) }));

// Mock heavily styled/animated child components to simplify the test tree
vi.mock('./components/welcome/SmartDemoStrip', () => ({
  default: () => <div data-testid="demo-strip">Strip</div>,
}));
vi.mock('./components/welcome/AnimatedLogo', () => ({
  default: () => <div data-testid="logo">Logo</div>,
}));
vi.mock('./components/ManualSetupForm', () => ({
  ManualSetupForm: ({
    onBack,
    onSuccess,
  }: {
    onBack: () => void;
    onSuccess: (game: GameConfig) => void;
  }) => (
    <div data-testid="manual-form">
      Manual Setup
      <button
        onClick={() =>
          onSuccess({
            id: 'new-game',
            name: 'New Game',
            game_type: GameType.GIMI,
            instance_path: 'C:/Instance',
            mod_path: 'C:/Mods',
            launch_mode: 'standalone',
            game_exe: 'C:/Game.exe',
            loader_exe: null,
            xxmi_launcher_exe: null,
            launch_args: null,
          })
        }
      >
        Finish
      </button>
      <button onClick={onBack}>Go Back</button>
    </div>
  ),
}));
vi.mock('./components/AutoDetectResult', () => ({
  AutoDetectResult: ({
    games,
    externalError,
    onConfirm,
    onAddMore,
    onBack,
    onRemoveGame,
    onDraftChange,
    selectedExecutables,
  }: {
    games: GameConfig[];
    externalError?: string | null;
    onConfirm: (games: GameConfig[]) => void;
    onAddMore: () => void;
    onBack: () => void;
    onRemoveGame: (id: string) => void;
    onDraftChange: (games: GameConfig[], selected: ReadonlyMap<string, string>) => void;
    selectedExecutables: ReadonlyMap<string, string>;
  }) => (
    <div data-testid="result-screen">
      {externalError && <div role="alert">{externalError}</div>}
      Result Screen: {games.length} games
      <button onClick={() => onConfirm(games)}>Result Continue</button>
      <button
        onClick={() =>
          onDraftChange(
            games.map((game) => ({ ...game, game_exe: 'C:/Detected/Game.exe' })),
            new Map(games.map((game) => [game.id, 'C:/Detected/Game.exe'])),
          )
        }
      >
        Configure executable
      </button>
      <span data-testid="draft-executable">{games[0]?.game_exe}</span>
      <span data-testid="selected-executable">{selectedExecutables.get(games[0]?.id)}</span>
      <button onClick={onAddMore}>Result Add More</button>
      <button onClick={onBack}>Result Back</button>
      <button onClick={() => onRemoveGame('new-game')}>Remove</button>
    </div>
  ),
}));

describe('WelcomeScreen (TC-03)', () => {
  const mockOnComplete = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('renders initial welcome state properly', () => {
    render(<WelcomeScreen onComplete={mockOnComplete} />);
    expect(screen.getByText('Set up your mod library')).toBeInTheDocument();
    expect(screen.getByText('Detect games with XXMI')).toBeInTheDocument();
    expect(screen.getByText('Add a game manually')).toBeInTheDocument();
  });

  it('switches to manual mode', () => {
    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Add a game manually'));

    // Confirm the WelcomeScreen elements are gone
    expect(screen.queryByText('Set up your mod library')).not.toBeInTheDocument();
    // Confirm the Manual form is present
    expect(screen.getByTestId('manual-form')).toBeInTheDocument();
  });

  it('runs auto-detect flow normally', async () => {
    (open as ReturnType<typeof vi.fn>).mockResolvedValue('C:\\Launcher');
    (invoke as ReturnType<typeof vi.fn>).mockResolvedValue([{ id: '1', name: 'AutoGame' }]);

    render(<WelcomeScreen onComplete={mockOnComplete} />);

    fireEvent.click(screen.getByText('Detect games with XXMI'));

    // Wait for async resolution to reach the Results component
    await waitFor(() => {
      expect(screen.getByTestId('result-screen')).toBeInTheDocument();
      expect(screen.getByText('Result Screen: 1 games')).toBeInTheDocument();
    });
  });

  it('shows scanning loader state during long auto_detect_games', async () => {
    (open as ReturnType<typeof vi.fn>).mockResolvedValue('C:\\Launcher');
    // Lock promise so it stays scanning
    let unblock: (value: unknown) => void = () => {};
    const block = new Promise((resolve) => {
      unblock = resolve;
    });
    (invoke as ReturnType<typeof vi.fn>).mockReturnValue(block);

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Detect games with XXMI'));

    await waitFor(() => {
      expect(screen.getByText(/Finding installed games/i)).toBeInTheDocument();
    });

    unblock([{ id: '1', name: 'AutoGame' } as unknown as GameConfig]);

    await waitFor(() => {
      expect(screen.getByTestId('result-screen')).toBeInTheDocument();
    });
  });

  it('shows error if auto-detect fails', async () => {
    (open as ReturnType<typeof vi.fn>).mockResolvedValue('C:\\Launcher');
    (invoke as ReturnType<typeof vi.fn>).mockRejectedValue('Fake error from backend');

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Detect games with XXMI'));

    await waitFor(() => {
      expect(screen.getByText('Fake error from backend')).toBeInTheDocument();
      // It bounces back to welcome screen automatically
      expect(screen.getByText('Set up your mod library')).toBeInTheDocument();
    });
  });

  it('handles result interactions', async () => {
    render(<WelcomeScreen onComplete={mockOnComplete} />);

    // Manually navigate to manual and simulate adding a game
    fireEvent.click(screen.getByText('Add a game manually'));
    fireEvent.click(screen.getByText('Finish')); // Trigger `onComplete` in our mock

    // Should bump to result screen
    await waitFor(() => {
      expect(screen.getByTestId('result-screen')).toBeInTheDocument();
    });

    // Check we can navigate from Result -> Manual
    fireEvent.click(screen.getByText('Result Add More'));
    await waitFor(() => {
      expect(screen.getByTestId('manual-form')).toBeInTheDocument();
    });

    // Go back to result
    fireEvent.click(screen.getByText('Go Back'));
    await waitFor(() => {
      expect(screen.getByTestId('result-screen')).toBeInTheDocument();
    });

    (invoke as ReturnType<typeof vi.fn>).mockResolvedValue(undefined);
    fireEvent.click(screen.getByText('Remove'));

    await waitFor(() => {
      expect(screen.getByText('Set up your mod library')).toBeInTheDocument();
    });
  });

  it('preserves executable drafts across adding another importer and passes them to saving', async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'begin_onboarding_indexing')
        return Promise.resolve({ session_id: 'session-executable' });
      if (command === 'reconcile_onboarding_indexing_game')
        return Promise.resolve({ status: 'Applied' });
      return Promise.resolve(undefined);
    });
    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Add a game manually'));
    fireEvent.click(screen.getByText('Finish'));
    await screen.findByTestId('result-screen');
    fireEvent.click(screen.getByText('Configure executable'));
    fireEvent.click(screen.getByText('Result Add More'));
    fireEvent.click(screen.getByText('Go Back'));
    expect(screen.getByTestId('draft-executable')).toHaveTextContent('C:/Detected/Game.exe');
    expect(screen.getByTestId('selected-executable')).toHaveTextContent('C:/Detected/Game.exe');
    fireEvent.click(screen.getByText('Result Continue'));
    await waitFor(() => expect(mockOnComplete).toHaveBeenCalledOnce());
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('save_onboarding_games', {
      games: [expect.objectContaining({ id: 'new-game', game_exe: 'C:/Detected/Game.exe' })],
    });
  });

  it('opens the dashboard after the first game and hands the remaining games to the backend', async () => {
    let finishActivation: () => void = () => undefined;
    const activation = new Promise<void>((resolve) => {
      finishActivation = resolve;
    });
    mockOnComplete.mockImplementationOnce(
      async (_games: GameConfig[], startBackgroundIndexing: () => Promise<void>) => {
        await activation;
        await startBackgroundIndexing();
      },
    );
    (open as ReturnType<typeof vi.fn>).mockResolvedValue('C:\\Launcher');
    (invoke as ReturnType<typeof vi.fn>).mockImplementation((command: string) => {
      if (command === 'auto_detect_games') {
        return Promise.resolve([
          { id: 'first-game', name: 'First Game' },
          { id: 'second-game', name: 'Second Game' },
        ]);
      }
      if (command === 'begin_onboarding_indexing') {
        return Promise.resolve({ session_id: 'session-1' });
      }
      if (command === 'reconcile_onboarding_indexing_game') {
        return Promise.resolve({ status: 'Applied' });
      }
      return Promise.resolve(undefined);
    });

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Detect games with XXMI'));
    await screen.findByText('Result Screen: 2 games');

    fireEvent.click(screen.getByText('Result Continue'));

    await waitFor(() => expect(mockOnComplete).toHaveBeenCalled());
    expect(screen.getByRole('heading', { name: 'Preparing your workspace' })).toBeInTheDocument();
    expect(screen.getByText('Checking game readiness')).toBeInTheDocument();
    expect(screen.queryByText(/Finishing indexing/)).not.toBeInTheDocument();
    expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).not.toContain(
      'continue_onboarding_indexing_in_background',
    );
    finishActivation();
    await waitFor(() =>
      expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toContain(
        'continue_onboarding_indexing_in_background',
      ),
    );
    const invokedCommands = vi.mocked(invoke).mock.calls.map(([command]) => command);
    expect(
      invokedCommands.filter((command) => command === 'reconcile_onboarding_indexing_game'),
    ).toHaveLength(1);
    expect(invokedCommands).toContain('continue_onboarding_indexing_in_background');
  });

  it('keeps the blocking progress on game one when another game prepares in background', async () => {
    let snapshotHandler: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === 'onboarding_indexing:snapshot_progress') {
        snapshotHandler = handler as (event: { payload: unknown }) => void;
      }
      return () => undefined;
    });
    let finishFirstGame: (result: { status: 'Applied' }) => void = () => undefined;
    const firstGameReconcile = new Promise<{ status: 'Applied' }>((resolve) => {
      finishFirstGame = resolve;
    });
    vi.mocked(open).mockResolvedValue('C:\\Launcher');
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'auto_detect_games') {
        return Promise.resolve([
          { id: 'first-game', name: 'First Game' },
          { id: 'second-game', name: 'Second Game' },
        ]);
      }
      if (command === 'begin_onboarding_indexing') {
        return Promise.resolve({ session_id: 'session-1' });
      }
      if (command === 'reconcile_onboarding_indexing_game') {
        return firstGameReconcile;
      }
      return Promise.resolve(undefined);
    });

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Detect games with XXMI'));
    await screen.findByText('Result Screen: 2 games');
    fireEvent.click(screen.getByText('Result Continue'));
    await waitFor(() => expect(snapshotHandler).toBeDefined());
    act(() => {
      snapshotHandler?.({
        payload: {
          session_id: 'session-1',
          game_id: 'second-game',
          phase: 'Classifying',
          completed_games: 0,
          total_games: 2,
          completed_roots: 7,
          total_roots: 10,
          folders_classified: 7,
          current_root: 'Other Game',
          elapsed_ms: 1_000,
        },
      });
    });

    expect(screen.getByText('Game 1 of 2 · First Game')).toBeInTheDocument();
    expect(screen.queryByText('Game 2 of 2 · Second Game')).not.toBeInTheDocument();
    expect(mockOnComplete).not.toHaveBeenCalled();

    finishFirstGame({ status: 'Applied' });
    await waitFor(() => expect(mockOnComplete).toHaveBeenCalled());
  });

  it('keeps onboarding open when the first game was not applied', async () => {
    (open as ReturnType<typeof vi.fn>).mockResolvedValue('C:\\Launcher');
    (invoke as ReturnType<typeof vi.fn>).mockImplementation((command: string) => {
      if (command === 'auto_detect_games') {
        return Promise.resolve([{ id: 'first-game', name: 'First Game' }]);
      }
      if (command === 'begin_onboarding_indexing') {
        return Promise.resolve({ session_id: 'session-1' });
      }
      if (command === 'reconcile_onboarding_indexing_game') {
        return Promise.resolve({ status: 'SourceUnavailable' });
      }
      return Promise.resolve(undefined);
    });

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Detect games with XXMI'));
    await screen.findByText('Result Screen: 1 games');

    fireEvent.click(screen.getByText('Result Continue'));

    await waitFor(() => {
      expect(mockOnComplete).not.toHaveBeenCalled();
    });
    expect(screen.getByRole('alert')).toHaveTextContent(
      'First Game could not be indexed. Fix the issue and try again before opening the dashboard.',
    );
  });

  it('waits for preparation listener registration before starting the indexing session', async () => {
    let finishRegistration: ((stop: () => void) => void) | undefined;
    vi.mocked(listen).mockImplementation((event) => {
      if (event === 'onboarding_indexing:snapshot_progress') {
        return new Promise((resolve) => {
          finishRegistration = resolve;
        });
      }
      return Promise.resolve(() => undefined);
    });
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'begin_onboarding_indexing')
        return Promise.resolve({ session_id: 'session-1' });
      if (command === 'reconcile_onboarding_indexing_game')
        return Promise.resolve({ status: 'Applied' });
      return Promise.resolve(undefined);
    });
    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Add a game manually'));
    fireEvent.click(screen.getByText('Finish'));
    await screen.findByTestId('result-screen');
    await act(async () => {
      fireEvent.click(screen.getByText('Result Continue'));
    });
    expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).not.toContain(
      'begin_onboarding_indexing',
    );
    await act(async () => {
      finishRegistration?.(() => undefined);
    });
    await waitFor(() => expect(mockOnComplete).toHaveBeenCalled());
  });

  it('shows phase-specific preparation progress without fabricating an overall percentage', async () => {
    let progressHandler: ((event: { payload: unknown }) => void) | undefined;
    let snapshotHandler: ((event: { payload: unknown }) => void) | undefined;
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      if (event === 'disk_reconcile:progress') {
        progressHandler = handler as unknown as (event: { payload: unknown }) => void;
      }
      if (event === 'onboarding_indexing:snapshot_progress') {
        snapshotHandler = handler as unknown as (event: { payload: unknown }) => void;
      }
      return () => undefined;
    });
    let unblock: () => void = () => {};
    const reconcile = new Promise<{ status: 'Applied' }>((resolve) => {
      unblock = () => resolve({ status: 'Applied' });
    });
    (invoke as ReturnType<typeof vi.fn>)
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce({
        session_id: 'session-1',
      })
      .mockReturnValueOnce(reconcile);

    render(<WelcomeScreen onComplete={mockOnComplete} />);
    fireEvent.click(screen.getByText('Add a game manually'));
    fireEvent.click(screen.getByText('Finish'));
    await screen.findByTestId('result-screen');
    fireEvent.click(screen.getByText('Result Continue'));

    expect(screen.queryByText(/%/)).not.toBeInTheDocument();

    await waitFor(() => expect(snapshotHandler).toBeDefined());
    act(() => {
      snapshotHandler?.({
        payload: {
          session_id: 'session-1',
          game_id: 'new-game',
          phase: 'Metadata',
          completed_games: 0,
          total_games: 1,
          completed_roots: 1,
          total_roots: 4,
          folders_classified: 0,
          current_root: 'Alice',
          elapsed_ms: 0,
        },
      });
    });
    expect(screen.getByRole('progressbar', { name: /preparation progress/i })).toHaveAttribute(
      'aria-valuenow',
      '1',
    );
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '4');
    expect(screen.getByText('Checking folder structure')).toBeInTheDocument();
    expect(screen.getByText('Elapsed 0s')).toBeInTheDocument();
    expect(screen.getByText('Current folder: Alice')).toBeInTheDocument();
    expect(screen.queryByText(/%/)).not.toBeInTheDocument();

    act(() => {
      snapshotHandler?.({
        payload: {
          session_id: 'session-1',
          game_id: 'new-game',
          phase: 'Classifying',
          completed_games: 0,
          total_games: 1,
          completed_roots: 2,
          total_roots: 4,
          folders_classified: 6,
          current_root: 'Bob',
          elapsed_ms: 1_500,
        },
      });
    });
    expect(screen.getByText('Classifying mod folders')).toBeInTheDocument();
    expect(screen.getByText('6 folders classified')).toBeInTheDocument();

    act(() => {
      snapshotHandler?.({
        payload: {
          session_id: 'session-1',
          game_id: 'new-game',
          phase: 'Classifying',
          completed_games: 0,
          total_games: 1,
          completed_roots: 1,
          total_roots: 4,
          folders_classified: 3,
          current_root: 'Stale Root',
          elapsed_ms: 2_000,
        },
      });
    });
    expect(screen.getByText('6 folders classified')).toBeInTheDocument();
    expect(screen.queryByText(/Stale Root/)).not.toBeInTheDocument();

    await waitFor(() => expect(progressHandler).toBeDefined());
    act(() => {
      progressHandler?.({
        payload: {
          game_id: 'new-game',
          run_id: 'session-1:new-game',
          reason: 'OnboardingCompleted',
          phase: 'ScanningRoots',
          completed_units: 1,
          total_units: 1,
          current_root: 'Alice',
          elapsed_ms: 1_000,
          eta_ms: 2_500,
        },
      });
    });
    expect(screen.getByRole('progressbar', { name: /current stage/i })).toHaveAttribute(
      'aria-valuenow',
      '1',
    );
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '1');
    act(() => {
      progressHandler?.({
        payload: {
          game_id: 'new-game',
          run_id: 'session-1:new-game',
          reason: 'OnboardingCompleted',
          phase: 'Projecting',
          completed_units: 64,
          total_units: 130,
          current_root: null,
          elapsed_ms: 3_000,
          eta_ms: null,
        },
      });
    });
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '64');
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '130');
    expect(screen.getByText('64 / 130 mods processed')).toBeInTheDocument();
    expect(screen.getByText('Current stage')).toBeInTheDocument();
    expect(screen.getByText('Current stage').closest('[aria-live]')).toHaveAttribute(
      'aria-busy',
      'true',
    );
    expect(screen.getByText('Game 1 of 1 · New Game')).toBeInTheDocument();
    expect(screen.getByText('Syncing library · Step 3 of 4')).toBeInTheDocument();
    expect(screen.queryByText(/%/)).not.toBeInTheDocument();

    act(() => {
      progressHandler?.({
        payload: {
          game_id: 'new-game',
          run_id: 'session-1:new-game',
          reason: 'OnboardingCompleted',
          phase: 'Finalizing',
          completed_units: 0,
          total_units: null,
          current_root: null,
          elapsed_ms: 4_000,
          eta_ms: null,
        },
      });
    });
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByText('Finishing indexing · Step 4 of 4')).toBeInTheDocument();

    act(() => {
      snapshotHandler?.({
        payload: {
          session_id: 'session-1',
          game_id: 'new-game',
          phase: 'Rechecking',
          completed_games: 0,
          total_games: 0,
          completed_roots: 0,
          total_roots: 0,
          folders_classified: 0,
          current_root: null,
          elapsed_ms: 0,
        },
      });
    });
    expect(screen.getByText('Library changed · checking again')).toBeInTheDocument();
    expect(screen.queryByText(/%/)).not.toBeInTheDocument();

    act(() => {
      progressHandler?.({
        payload: {
          game_id: 'new-game',
          run_id: 'session-1:new-game:1',
          reason: 'OnboardingCompleted',
          phase: 'Projecting',
          completed_units: 64,
          total_units: 130,
          current_root: null,
          elapsed_ms: 500,
          eta_ms: null,
        },
      });
    });
    expect(screen.getByText('Syncing library · Step 3 of 4')).toBeInTheDocument();
    expect(screen.queryByText('Library changed · checking again')).not.toBeInTheDocument();

    unblock();
    await waitFor(() => expect(mockOnComplete).toHaveBeenCalled());
  });

  it('resubscribes after a transient preparation listener error when the user retries', async () => {
    let registrations = 0;
    vi.mocked(listen).mockImplementation(async (event) => {
      if (event === 'onboarding_indexing:snapshot_progress' && ++registrations === 1) {
        throw new Error('Preparation listener unavailable');
      }
      return () => undefined;
    });
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'begin_onboarding_indexing')
        return Promise.resolve({ session_id: 'session-1' });
      if (command === 'reconcile_onboarding_indexing_game')
        return Promise.resolve({ status: 'Applied' });
      return Promise.resolve(undefined);
    });
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      render(<WelcomeScreen onComplete={mockOnComplete} />);
      fireEvent.click(screen.getByText('Add a game manually'));
      fireEvent.click(screen.getByText('Finish'));
      await screen.findByTestId('result-screen');
      fireEvent.click(screen.getByText('Result Continue'));
      expect(await screen.findByRole('alert')).toHaveTextContent(
        'Preparation listener unavailable',
      );
      expect(mockOnComplete).not.toHaveBeenCalled();
      fireEvent.click(screen.getByText('Result Continue'));
      await waitFor(() => expect(mockOnComplete).toHaveBeenCalledTimes(1));
      expect(registrations).toBe(2);
    } finally {
      consoleError.mockRestore();
    }
  });
});
