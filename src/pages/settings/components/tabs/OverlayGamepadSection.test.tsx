import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { OverlayGamepadSection } from './OverlayGamepadSection';

const mockGetOverlayState = vi.fn();
const mockSaveOverlayGamepadConfig = vi.fn();
const mockToggleIngameOverlay = vi.fn();
const mockAddToast = vi.fn();
const mockPublishInvalidations = vi.fn();

let mockSettingsRevision = 3;

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getOverlayState: (...args: unknown[]) => mockGetOverlayState(...args),
    saveOverlayGamepadConfig: (...args: unknown[]) => mockSaveOverlayGamepadConfig(...args),
    toggleIngameOverlay: (...args: unknown[]) => mockToggleIngameOverlay(...args),
  },
}));

vi.mock('@/entities/settings', () => ({
  useSettingsValue: () => ({
    settings: {
      revision: mockSettingsRevision,
      tray: { close_to_tray: true },
      hotkeys: {
        enabled: true,
        safe_mode: 'F5',
        next_preset: 'Ctrl+F5',
        prev_preset: 'Shift+F5',
        toggle_overlay: 'F7',
      },
    },
  }),
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: {
    getState: () => ({ addToast: mockAddToast }),
  },
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryInvalidations: (...args: unknown[]) => mockPublishInvalidations(...args),
}));

const baseOverlayState = {
  revision: 3,
  active_game_id: 'gimi',
  active_game_name: 'Genshin',
  safe_mode_active: false,
  language: 'en',
  theme: 'onyx',
  overlay: {
    enabled: false,
    shortcut: 'Alt+W',
    width: 1120,
    height: 680,
    x: null,
    y: null,
  },
  gamepad: {
    enabled: false,
    toggle_overlay_combo: 'Back+Start',
    filter_active_combo: 'Back+A',
    vibration_enabled: true,
    deadzone: 8000,
  },
};

describe('OverlayGamepadSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockSettingsRevision = 3;
    mockGetOverlayState.mockResolvedValue(baseOverlayState);
  });

  it('enables overlay, saves with current revision, and invalidates settings query', async () => {
    mockSaveOverlayGamepadConfig.mockResolvedValue({
      ...baseOverlayState,
      revision: 4,
      overlay: { ...baseOverlayState.overlay, enabled: true },
    });

    render(<OverlayGamepadSection />);
    await waitFor(() => expect(mockGetOverlayState).toHaveBeenCalledOnce());

    const toggles = screen.getAllByRole('checkbox');
    fireEvent.click(toggles[0]!);
    const saveBtn = screen.getByRole('button', { name: /Save overlay settings/i });
    expect(saveBtn).toBeEnabled();

    fireEvent.click(saveBtn);
    await waitFor(() =>
      expect(mockSaveOverlayGamepadConfig).toHaveBeenCalledWith(
        3,
        expect.objectContaining({ enabled: true, shortcut: 'Alt+W' }),
        expect.objectContaining({ enabled: false }),
      ),
    );
    expect(mockPublishInvalidations).toHaveBeenCalled();
  });

  it('shows inline error on failed save and refreshes revision so retry succeeds', async () => {
    mockSaveOverlayGamepadConfig
      .mockRejectedValueOnce(
        "Could not register 'alt+KeyW' (In-Game Overlay): HotKey already registered",
      )
      .mockResolvedValueOnce({
        ...baseOverlayState,
        revision: 6,
        overlay: { ...baseOverlayState.overlay, enabled: true, shortcut: 'Ctrl+Alt+O' },
      });

    render(<OverlayGamepadSection />);
    await waitFor(() => expect(mockGetOverlayState).toHaveBeenCalledTimes(1));

    mockGetOverlayState.mockResolvedValueOnce({ ...baseOverlayState, revision: 5 });

    fireEvent.click(screen.getAllByRole('checkbox')[0]!);
    fireEvent.click(screen.getByRole('button', { name: /Save overlay settings/i }));

    expect(
      await screen.findByText(/Could not register 'alt\+KeyW' \(In-Game Overlay\)/i),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByPlaceholderText('Alt+W'), {
      target: { value: 'Ctrl+Alt+O' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Save overlay settings/i }));

    await waitFor(() =>
      expect(mockSaveOverlayGamepadConfig).toHaveBeenNthCalledWith(
        2,
        5,
        expect.objectContaining({ enabled: true, shortcut: 'Ctrl+Alt+O' }),
        expect.any(Object),
      ),
    );
  });

  it('blocks saving when enabled overlay shortcut collides with global hotkeys', async () => {
    render(<OverlayGamepadSection />);
    await waitFor(() => expect(mockGetOverlayState).toHaveBeenCalledOnce());

    fireEvent.click(screen.getAllByRole('checkbox')[0]!);
    fireEvent.change(screen.getByPlaceholderText('Alt+W'), { target: { value: 'F7' } });

    expect(screen.getByRole('alert')).toHaveTextContent(/F7/);
    expect(screen.getByRole('button', { name: /Save overlay settings/i })).toBeDisabled();
  });
});
