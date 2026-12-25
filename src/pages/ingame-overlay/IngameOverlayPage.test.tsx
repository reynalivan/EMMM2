import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, render, waitFor } from '../../tests/testing/test-utils';
import IngameOverlayPage from './IngameOverlayPage';

const mocks = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload?: unknown }) => void>(),
  unlistenFns: new Map<string, ReturnType<typeof vi.fn>>(),
  deferredResolvers: [] as Array<(fn: () => void) => void>,
  getOverlayState: vi.fn(),
  getWorkspaceStructure: vi.fn(),
  getOverlayKeybinds: vi.fn(),
  overlayPressModHotkey: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((event: string, cb: (ev: { payload?: unknown }) => void) => {
    mocks.listeners.set(event, cb);
    const unlisten = vi.fn();
    mocks.unlistenFns.set(event, unlisten);
    return new Promise<() => void>((resolve) => {
      mocks.deferredResolvers.push(() => resolve(unlisten));
    });
  }),
}));

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onResized: vi.fn().mockResolvedValue(vi.fn()),
    onMoved: vi.fn().mockResolvedValue(vi.fn()),
    outerSize: vi.fn().mockResolvedValue({ width: 1120, height: 680 }),
    outerPosition: vi.fn().mockResolvedValue({ x: 10, y: 20 }),
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getOverlayState: (...args: unknown[]) => mocks.getOverlayState(...args),
    getWorkspaceStructure: (...args: unknown[]) => mocks.getWorkspaceStructure(...args),
    getOverlayKeybinds: (...args: unknown[]) => mocks.getOverlayKeybinds(...args),
    overlayPressModHotkey: (...args: unknown[]) => mocks.overlayPressModHotkey(...args),
    saveOverlayBounds: vi.fn().mockResolvedValue(undefined),
    bulkToggleMods: vi.fn().mockResolvedValue({}),
    hideIngameOverlay: vi.fn().mockResolvedValue(undefined),
    reloadGameConfigConfirmed: vi.fn().mockResolvedValue(undefined),
  },
}));

describe('IngameOverlayPage listener hygiene', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.sessionStorage.clear();
    mocks.listeners.clear();
    mocks.unlistenFns.clear();
    mocks.deferredResolvers = [];
    mocks.getOverlayState.mockResolvedValue({
      active_game_id: 'gimi',
      theme: 'onyx',
      language: 'en',
      safe_mode_active: false,
      overlay: {
        enabled: true,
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
    });
    mocks.getWorkspaceStructure.mockResolvedValue({
      objects: [
        {
          name: 'Ayaka',
          display_name: 'Ayaka',
          folder_path: 'Ayaka',
          id: 'obj-1',
          safe_mod_count: 1,
          mod_count: 1,
        },
      ],
      selection: { selected_object_folder_path: 'Ayaka' },
      explorer: { children: [] },
    });
    mocks.getOverlayKeybinds.mockResolvedValue({ safe_mode_active: false, objects: [] });
    mocks.overlayPressModHotkey.mockResolvedValue(null);
  });

  it('calls resolved unlisten functions immediately when unmounted before listen resolves', async () => {
    const { unmount } = render(<IngameOverlayPage />);
    await waitFor(() => expect(mocks.deferredResolvers).toHaveLength(5));

    unmount();

    await act(async () => {
      for (const resolve of mocks.deferredResolvers) {
        resolve(vi.fn());
      }
      await Promise.resolve();
    });

    expect(mocks.unlistenFns.get('overlay:gamepad-input')).toHaveBeenCalledOnce();
    expect(mocks.unlistenFns.get('overlay:shown')).toHaveBeenCalledOnce();
    expect(mocks.unlistenFns.get('overlay:config-changed')).toHaveBeenCalledOnce();
    expect(mocks.unlistenFns.get('cli:switch-game')).toHaveBeenCalledOnce();
  });

  it('switches to Keybinds tab, renders Unicode labels, human keycaps, conflicts, and triggers hotkeys', async () => {
    mocks.getOverlayKeybinds.mockResolvedValue({
      safe_mode_active: false,
      objects: [
        {
          object_name: 'Ayaka',
          object_folder_path: 'Ayaka',
          conflict_count: 1,
          entries: [
            {
              mod_name: 'ModA',
              mod_folder_path: 'Ayaka/ModA',
              section_name: 'Key服装切换',
              control_label: '服装切换',
              key: 'VK_OEM_3',
              back: 'VK_PRIOR',
              binding_type: 'cycle',
              cycle_summary: '2 options: 默认 -> 泳装',
              is_conflict: true,
            },
          ],
        },
        {
          object_name: 'Furina',
          object_folder_path: 'Furina',
          conflict_count: 0,
          entries: [
            {
              mod_name: 'ModF',
              mod_folder_path: 'Furina/ModF',
              section_name: 'KeyHat',
              control_label: 'Hat',
              key: 'K',
              back: null,
              binding_type: 'toggle',
              cycle_summary: '[5 states]',
              is_conflict: false,
            },
          ],
        },
      ],
    });

    const { getByRole, findByText, queryByText } = render(<IngameOverlayPage />);
    await waitFor(() => expect(mocks.deferredResolvers).toHaveLength(5));
    await act(async () => {
      for (const resolve of mocks.deferredResolvers) resolve(vi.fn());
    });

    const { fireEvent } = await import('@testing-library/react');
    expect(getByRole('button', { name: 'Active' })).toBeInTheDocument();
    expect(getByRole('button', { name: 'Info' })).toBeInTheDocument();

    fireEvent.click(getByRole('tab', { name: 'Keybinds' }));

    await waitFor(() => expect(mocks.getOverlayKeybinds).toHaveBeenCalledWith('gimi'));
    expect(queryByText('Info')).not.toBeInTheDocument();
    expect(await findByText('服装切换')).toBeInTheDocument();
    expect(await findByText('`')).toBeInTheDocument();
    expect(queryByText('(VK_OEM_3)')).not.toBeInTheDocument();
    expect(await findByText('2 options: 默认 -> 泳装')).toBeInTheDocument();
    expect(await findByText('1 binding conflict(s) detected')).toBeInTheDocument();
    expect(queryByText('Hat')).not.toBeInTheDocument();

    fireEvent.click(getByRole('button', { name: 'All objects' }));
    expect(await findByText('Hat')).toBeInTheDocument();
    expect(queryByText('[5 states]')).not.toBeInTheDocument();

    fireEvent.click(getByRole('button', { name: 'Conflicts (1)' }));
    expect(queryByText('Hat')).not.toBeInTheDocument();
    expect(await findByText('服装切换')).toBeInTheDocument();

    fireEvent.click(getByRole('button', { name: /`.*VK_OEM_3/ }));
    expect(mocks.overlayPressModHotkey).toHaveBeenCalledWith('VK_OEM_3');
  });

  it('jumps cleanly from Info drawer View keybinds button to Keybinds tab filtered to that mod', async () => {
    mocks.getWorkspaceStructure.mockResolvedValue({
      objects: [
        {
          name: 'Ayaka',
          display_name: 'Ayaka',
          folder_path: 'Ayaka',
          id: 'obj-1',
          safe_mod_count: 1,
          mod_count: 1,
        },
      ],
      selection: { selected_object_folder_path: 'Ayaka' },
      explorer: {
        children: [
          {
            name: 'ModA',
            display_name: 'ModA',
            path: 'Ayaka/ModA',
            is_directory: true,
            is_enabled: true,
            is_safe: true,
            is_safety_classified: true,
            capabilities: { can_toggle: true },
          },
        ],
      },
    });
    mocks.getOverlayKeybinds.mockResolvedValue({
      safe_mode_active: false,
      objects: [
        {
          object_name: 'Ayaka',
          object_folder_path: 'Ayaka',
          conflict_count: 0,
          entries: [
            {
              mod_name: 'ModA',
              mod_folder_path: 'Ayaka/ModA',
              section_name: 'KeyOutfit',
              control_label: 'Outfit',
              key: 'K',
              back: null,
              binding_type: 'toggle',
              cycle_summary: null,
              is_conflict: false,
            },
          ],
        },
      ],
    });

    const { getByRole, findByText } = render(<IngameOverlayPage />);
    await waitFor(() => expect(mocks.deferredResolvers).toHaveLength(5));
    await act(async () => {
      for (const resolve of mocks.deferredResolvers) resolve(vi.fn());
    });

    const { fireEvent } = await import('@testing-library/react');
    expect(await findByText('ModA')).toBeInTheDocument();
    fireEvent.click(getByRole('button', { name: 'Info' }));
    const jumpBtn = getByRole('button', { name: /View keybinds/i });
    fireEvent.click(jumpBtn);

    expect(await findByText('Outfit')).toBeInTheDocument();
  });

  it('ignores stale workspace responses that resolve out of order', async () => {
    window.sessionStorage.setItem(
      'emmm.overlay.session.v1',
      JSON.stringify({ selectedObjectPath: 'Ayaka', query: '', activeOnly: false }),
    );
    let resolveFirst!: (val: unknown) => void;
    let resolveSecond!: (val: unknown) => void;
    mocks.getWorkspaceStructure
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveFirst = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSecond = resolve;
          }),
      );

    const { findByText, queryByText } = render(<IngameOverlayPage />);
    await waitFor(() => expect(mocks.deferredResolvers).toHaveLength(5));
    await act(async () => {
      for (const resolve of mocks.deferredResolvers) resolve(vi.fn());
    });

    await waitFor(() => expect(mocks.getWorkspaceStructure).toHaveBeenCalledTimes(1));

    // Trigger a second workspace load via overlay:shown before first resolves.
    await act(async () => {
      mocks.listeners.get('overlay:shown')?.({});
    });
    await waitFor(() => expect(mocks.getWorkspaceStructure).toHaveBeenCalledTimes(2));

    await act(async () => {
      resolveSecond({
        objects: [
          {
            name: 'Ayaka',
            display_name: 'Ayaka',
            folder_path: 'Ayaka',
            id: 'obj-1',
            safe_mod_count: 1,
            mod_count: 1,
          },
        ],
        selection: { selected_object_folder_path: 'Ayaka' },
        explorer: {
          children: [
            {
              name: 'FreshMod',
              display_name: 'FreshMod',
              path: 'Ayaka/FreshMod',
              is_directory: true,
              is_enabled: true,
              is_safe: true,
              is_safety_classified: true,
              capabilities: { can_toggle: true },
            },
          ],
        },
      });
    });

    expect(await findByText('FreshMod')).toBeInTheDocument();

    await act(async () => {
      resolveFirst({
        objects: [
          {
            name: 'Ayaka',
            display_name: 'Ayaka',
            folder_path: 'Ayaka',
            id: 'obj-1',
            safe_mod_count: 1,
            mod_count: 1,
          },
        ],
        selection: { selected_object_folder_path: 'Ayaka' },
        explorer: {
          children: [
            {
              name: 'StaleMod',
              display_name: 'StaleMod',
              path: 'Ayaka/StaleMod',
              is_directory: true,
              is_enabled: true,
              is_safe: true,
              is_safety_classified: true,
              capabilities: { can_toggle: true },
            },
          ],
        },
      });
    });

    expect(queryByText('StaleMod')).not.toBeInTheDocument();
    expect(await findByText('FreshMod')).toBeInTheDocument();
  });

  it('auto-switches footer input glyphs between keyboard and gamepad on last input device', async () => {
    const { container, getByText } = render(<IngameOverlayPage />);
    await waitFor(() => expect(mocks.deferredResolvers).toHaveLength(5));
    await act(async () => {
      for (const resolve of mocks.deferredResolvers) resolve(vi.fn());
    });

    const footer = container.querySelector('footer');
    expect(footer).toHaveAttribute('data-input-device', 'keyboard');
    expect(getByText('ESC')).toBeInTheDocument();

    await act(async () => {
      mocks.listeners.get('overlay:gamepad-input')?.({
        payload: { kind: 'button', button: 'dpad_down' },
      });
    });

    expect(footer).toHaveAttribute('data-input-device', 'gamepad');
    expect(getByText('LB')).toBeInTheDocument();

    const { fireEvent } = await import('@testing-library/react');
    fireEvent.keyDown(window, { key: 'ArrowDown' });

    expect(footer).toHaveAttribute('data-input-device', 'keyboard');
    expect(getByText('PGUP')).toBeInTheDocument();
  });
});
