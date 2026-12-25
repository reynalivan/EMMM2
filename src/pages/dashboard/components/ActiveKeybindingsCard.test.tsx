import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ActiveKeyBinding } from '@/entities/settings';
import { ActiveKeybindingsCard } from './ActiveKeybindingsCard';

const mocks = vi.hoisted(() => ({
  saveHotkeyConfiguration: vi.fn(),
  setWorkspaceView: vi.fn(),
  setSettingsTab: vi.fn(),
  toastError: vi.fn(),
  settings: {
    hotkeys: {
      enabled: true,
      preset_status_overlay_enabled: false,
      game_notification_overlay_enabled: false,
      safe_mode: 'F5',
      next_preset: 'Ctrl+F5',
      prev_preset: 'Shift+F5',
      toggle_overlay: 'F7',
    },
    key_viewer: {
      enabled: true,
    },
  },
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    settings: mocks.settings,
    saveHotkeyConfiguration: mocks.saveHotkeyConfiguration,
  }),
}));

vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: Record<string, unknown>) => unknown) =>
    selector({
      setWorkspaceView: mocks.setWorkspaceView,
      setSettingsTab: mocks.setSettingsTab,
    }),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    error: (...args: unknown[]) => mocks.toastError(...args),
    success: vi.fn(),
    warning: vi.fn(),
  },
}));

vi.mock('./ActiveKeybindingsRows', () => ({
  KeybindingGroupHeader: ({
    group,
    onToggle,
  }: {
    group: { folderName: string; folderPath: string };
    onToggle: () => void;
  }) => (
    <button type="button" onClick={onToggle}>
      group:{group.folderName}
    </button>
  ),
  ActiveKeybindingTableRow: ({ keybinding }: { keybinding: ActiveKeyBinding }) => (
    <tr data-testid="kb-row">
      <td>{keybinding.section_name}</td>
    </tr>
  ),
  ActiveKeybindingDesktopRow: ({ keybinding }: { keybinding: ActiveKeyBinding }) => (
    <div data-testid="kb-desktop-row">{keybinding.section_name}</div>
  ),
  ActiveKeybindingMobileCard: ({ keybinding }: { keybinding: ActiveKeyBinding }) => (
    <div data-testid="kb-mobile">{keybinding.section_name}</div>
  ),
}));

const sampleBindings: ActiveKeyBinding[] = [
  {
    mod_name: 'Amber Skin',
    folder_path: 'E:/Mods/Amber/SkinA',
    object_type: 'Character',
    matched_alias_name: 'Amber',
    section_name: 'KeySwap',
    key: 'K',
    back: null,
    control_kind: 'key_binding',
    value_summary: null,
  },
  {
    mod_name: 'Sword Glow',
    folder_path: 'E:/Mods/Weapon/SwordGlow',
    object_type: 'Weapon',
    matched_alias_name: 'Sword',
    section_name: 'KeyGlow',
    key: 'G',
    back: null,
    control_kind: 'key_toggle',
    value_summary: null,
  },
];

describe('ActiveKeybindingsCard', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.saveHotkeyConfiguration.mockResolvedValue(undefined);
  });

  it('filters keybindings by search query and toggles KeyViewer with error reporting', async () => {
    mocks.saveHotkeyConfiguration.mockRejectedValueOnce(new Error('save failed'));
    render(
      <ActiveKeybindingsCard
        keybindings={sampleBindings}
        isLoading={false}
        isError={false}
        gameId="g1"
      />,
    );

    expect(screen.getAllByTestId('kb-row')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Preview overlay' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Collapse all mods' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Collapse all mods' }));
    expect(screen.queryAllByTestId('kb-row')).toHaveLength(0);
    fireEvent.click(screen.getByRole('button', { name: 'Expand all mods' }));
    expect(screen.getAllByTestId('kb-row')).toHaveLength(2);

    const searchInput = screen.getByRole('searchbox', { name: 'Search active key mappings' });
    fireEvent.change(searchInput, { target: { value: 'Sword' } });

    expect(screen.getAllByTestId('kb-row')).toHaveLength(1);
    expect(screen.getAllByTestId('kb-row')[0]).toHaveTextContent('KeyGlow');

    const toggle = screen.getByRole('checkbox');
    fireEvent.click(toggle);

    await waitFor(() => expect(mocks.saveHotkeyConfiguration).toHaveBeenCalled());
    await waitFor(() => expect(mocks.toastError).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Open hotkey settings' }));
    expect(mocks.setSettingsTab).toHaveBeenCalledWith('keyviewer');
    expect(mocks.setWorkspaceView).toHaveBeenCalledWith('settings');
  });
});
