import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { TFunction } from 'i18next';
import { createElement } from 'react';
import type { HotkeyConfig } from '@/entities/settings';
import type { KeyViewerRuntimeDiagnostics } from '@/shared/api/tauri/bindings';
import { detectConflicts } from '../../utils/hotkeyConflicts';
import { fireEvent, render, screen, waitFor, within } from '../../../../tests/testing/test-utils';
import HotkeyTab from './HotkeyTab';

const mockSaveSettingsAsync = vi.fn();
const mockGetReloadKey = vi.fn();
const mockGetKeyviewerRuntimeDiagnostics = vi.fn();
let activeGameId: string | null = null;

const inactiveSettings = {
  active_game_id: null,
  hotkeys: {
    enabled: true,
    safe_mode: 'F5',
    next_preset: 'Ctrl+F5',
    prev_preset: 'Shift+F5',
    toggle_overlay: 'F7',
  },
  keyviewer: { enabled: true },
};

const activeSettings = { ...inactiveSettings, active_game_id: 'gimi' };

vi.mock('@/entities/settings', () => {
  const getSettings = () => (activeGameId === 'gimi' ? activeSettings : inactiveSettings);
  return {
    useSettings: () => ({
      settings: getSettings(),
      saveHotkeyConfiguration: mockSaveSettingsAsync,
    }),
    useSettingsValue: () => ({
      settings: getSettings(),
    }),
  };
});

vi.mock('../../../../shared/api/tauri/bindings', () => ({
  commands: {
    getReloadKey: (...args: unknown[]) => mockGetReloadKey(...args),
    getKeyviewerRuntimeDiagnostics: (...args: unknown[]) =>
      mockGetKeyviewerRuntimeDiagnostics(...args),
    saveHotkeyConfiguration: vi.fn(),
    getOverlayState: vi.fn().mockResolvedValue({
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
    }),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector?: (state: { addToast: ReturnType<typeof vi.fn> }) => unknown) => {
    const state = { addToast: vi.fn() };
    return selector ? selector(state) : state;
  },
}));

const translate = ((key: string, values?: Record<string, unknown>) =>
  `${key}:${JSON.stringify(values ?? {})}`) as TFunction;

const defaults: HotkeyConfig = {
  enabled: true,
  preset_status_overlay_enabled: false,
  safe_mode: 'F5',
  next_preset: 'Ctrl+F5',
  prev_preset: 'Shift+F5',
  toggle_overlay: 'F7',
};

describe('hotkey conflict detection & simplified 2-tab layout', () => {
  beforeEach(() => {
    activeGameId = null;
    mockSaveSettingsAsync.mockClear();
    mockGetReloadKey.mockResolvedValue(null);
    mockGetKeyviewerRuntimeDiagnostics.mockResolvedValue(null);
  });

  it('keeps the modifier-based defaults clear of package keys', () => {
    expect(
      detectConflicts(
        defaults,
        [
          { label: 'package', key: 'F6' },
          { label: 'frame analysis', key: 'F8' },
          { label: 'reload', key: 'F10' },
        ],
        translate,
      ),
    ).toEqual([]);
  });

  it('reports a runtime-reserved collision', () => {
    const conflicts = detectConflicts(
      { ...defaults, next_preset: 'f10' },
      [{ label: 'reload', key: 'F10' }],
      translate,
    );

    expect(conflicts).toHaveLength(1);
    expect(conflicts[0]).toContain('reserved_message');
  });

  it('renders clearly separated Hotkeys, Notification helper, and Floating Mod Window cards without sub-tabs', () => {
    render(createElement(HotkeyTab));

    expect(screen.queryAllByRole('tab')).toHaveLength(0);
    expect(screen.getByLabelText('Safe Mode')).toBeInTheDocument();
    expect(screen.getByLabelText('Next preset')).toBeInTheDocument();
    expect(screen.getByLabelText('Previous preset')).toBeInTheDocument();
    expect(screen.getByText('Notification helper')).toBeInTheDocument();
    expect(screen.getByText('Floating Mod Window & Gamepad')).toBeInTheDocument();
    expect(screen.queryByText(/Collection preset shortcuts/i)).not.toBeInTheDocument();
  });

  it('saves game notifications independently while global hotkeys are disabled', async () => {
    render(createElement(HotkeyTab));
    const globalHotkeys = screen.getByRole('region', { name: 'Global hotkeys' });
    fireEvent.click(within(globalHotkeys).getByRole('checkbox', { name: 'Enabled' }));
    const gameNotice = screen.getByRole('checkbox', {
      name: /Notifications above the game|In-game notifications/i,
    });
    expect(gameNotice).not.toBeChecked();
    expect(gameNotice).not.toBeDisabled();
    fireEvent.click(gameNotice);
    fireEvent.click(screen.getByRole('button', { name: 'Save controls' }));
    await waitFor(() => expect(mockSaveSettingsAsync).toHaveBeenCalledOnce());
    expect(mockSaveSettingsAsync).toHaveBeenCalledWith(
      0,
      expect.objectContaining({
        enabled: false,
        game_notification_overlay_enabled: true,
      }),
      expect.objectContaining({ enabled: true }),
    );
  });

  it('renders KeyViewer HUD standalone mode without advanced layout or diagnostics clutter and saves nudge edits', async () => {
    render(createElement(HotkeyTab, { mode: 'keyviewer' }));

    expect(screen.getByLabelText('Toggle overlay')).toBeInTheDocument();
    expect(screen.queryByText('Runtime Status & Diagnostics')).not.toBeInTheDocument();
    expect(screen.queryByText('Advanced layout, page keys & format')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Nudge right' }));
    fireEvent.click(screen.getByRole('button', { name: 'Save controls' }));

    await waitFor(() => expect(mockSaveSettingsAsync).toHaveBeenCalledOnce());
    expect(mockSaveSettingsAsync).toHaveBeenCalledWith(
      0,
      expect.objectContaining({ enabled: true }),
      expect.objectContaining({
        enabled: true,
        overlay_offset_x_pct: 5,
        overlay_offset_y_pct: 0,
      }),
    );
  });

  it('flags reload_binding collision and clears dirty state on reset', async () => {
    activeGameId = 'gimi';
    mockGetKeyviewerRuntimeDiagnostics.mockResolvedValue({
      last_sync_unix_ms: Date.UTC(2026, 8, 14, 8, 30),
      publication: 'published',
      reload: 'manual',
      reload_binding: 'F7',
      cleanup_automatic_disabled: false,
    } satisfies KeyViewerRuntimeDiagnostics);

    render(createElement(HotkeyTab, { mode: 'keyviewer' }));

    expect(
      await screen.findByText(/Toggle overlay conflicts with Reload binding on "F7"/i),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save controls' })).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: 'Nudge right' }));
    const resetButton = screen.getByRole('button', { name: 'Reset All to Defaults' });
    expect(resetButton).not.toBeDisabled();
    fireEvent.click(resetButton);
    expect(screen.getByRole('button', { name: 'Reset All to Defaults' })).toBeDisabled();
  });

  it('saves card_image render mode when selected', async () => {
    mockSaveSettingsAsync.mockResolvedValue(undefined);
    render(createElement(HotkeyTab, { mode: 'keyviewer' }));

    const textOnlyCard = screen.getByRole('radio', { name: /Text only/i });
    const cardImageCard = screen.getByRole('radio', { name: /Card image/i });
    expect(textOnlyCard).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByTestId('keyviewer-card-canvas-sample')).not.toBeInTheDocument();
    expect(screen.getByRole('radiogroup', { name: 'Theme' })).toBeInTheDocument();
    expect(screen.queryByText('Contrast theme')).not.toBeInTheDocument();

    fireEvent.click(cardImageCard);
    expect(cardImageCard).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByTestId('keyviewer-card-canvas-sample')).toBeInTheDocument();
    expect(screen.getByTestId('keyviewer-preview-mode-badge')).toHaveTextContent(
      'Card image (Beta)',
    );

    fireEvent.click(screen.getByRole('button', { name: 'Save controls' }));

    await waitFor(() => expect(mockSaveSettingsAsync).toHaveBeenCalledOnce());
    expect(mockSaveSettingsAsync).toHaveBeenCalledWith(
      0,
      expect.any(Object),
      expect.objectContaining({ render_mode: 'card_image' }),
    );
  });
});
