import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render as rtlRender, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { ModPreferencesDto } from '@/shared/api/tauri/bindings';
import ModPreferencesSection from './ModPreferencesSection';

vi.unmock('@tanstack/react-query');

function render(ui: ReactElement) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return rtlRender(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string | number>) => {
      if (!values) return key;
      const suffix = Object.entries(values)
        .filter(([k]) => k !== 'defaultValue')
        .map(([k, v]) => `${k}=${v}`)
        .join(',');
      return suffix ? `${key}:${suffix}` : key;
    },
  }),
}));

function samplePrefs(overrides: Partial<ModPreferencesDto> = {}): ModPreferencesDto {
  return {
    variables: [
      {
        var_name: '$outfit',
        display_label: 'outfit',
        current_value: '0',
        default_value: '0',
        control_kind: 'cycle',
        allowed_options: [
          { value: '0', label: 'Default' },
          { value: '1', label: 'Casual' },
        ],
        key_binding: 'K',
        raw_user_ini_key: null,
        is_dirty_in_user_ini: false,
        is_persisted: false,
        can_auto_persist: true,
        frame_reset_detected: false,
        ini_rel_path: 'mod.ini',
      },
    ],
    key_cycles: [],
    has_user_ini: false,
    user_ini_path: null,
    disable_binding: null,
    unpersisted_count: 1,
    has_orig_backup: false,
    has_stash: false,
    has_live_mirror: false,
    ...overrides,
  };
}

describe('ModPreferencesSection', () => {
  it('shows reset warning and triggers one-click auto-persist with restore when orig exists', async () => {
    const onEnablePersist = vi.fn().mockResolvedValue(undefined);
    const onRestoreOriginal = vi.fn().mockResolvedValue(undefined);
    render(
      <ModPreferencesSection
        preferences={samplePrefs({ has_orig_backup: true })}
        isLoading={false}
        isSaving={false}
        onSave={vi.fn()}
        onSaveAsDefault={vi.fn()}
        onEnablePersist={onEnablePersist}
        onRestoreOriginal={onRestoreOriginal}
        onResetDefaults={vi.fn()}
        onPurgeOrphans={vi.fn()}
      />,
    );

    expect(screen.getByText('preview:preferences.resets_banner:count=1')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.remember_btn' }));
    await waitFor(() => expect(onEnablePersist).toHaveBeenCalledTimes(1));

    // Destructive actions live inside More menu and require confirmation.
    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.more_actions' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'preview:preferences.restore_orig' }));
    expect(onRestoreOriginal).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    fireEvent.click(
      within(dialog).getByRole('button', { name: 'preview:preferences.restore_orig' }),
    );
    await waitFor(() => expect(onRestoreOriginal).toHaveBeenCalledTimes(1));
  });

  it('allows saving selected or active in-game state directly as INI default even without user ini', async () => {
    const onSaveAsDefault = vi.fn().mockResolvedValue(undefined);
    render(
      <ModPreferencesSection
        preferences={samplePrefs()}
        isLoading={false}
        isSaving={false}
        onSave={vi.fn()}
        onSaveAsDefault={onSaveAsDefault}
        onResetDefaults={vi.fn()}
        onPurgeOrphans={vi.fn()}
      />,
    );

    fireEvent.change(screen.getByLabelText('outfit'), { target: { value: '1' } });
    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.save_default' }));
    await waitFor(() =>
      expect(onSaveAsDefault).toHaveBeenCalledWith([{ key: '$outfit', value: '1' }]),
    );
  });

  it('keeps More menu focused on per-mod actions and hides live sync when already persisted', () => {
    const baseVar = samplePrefs().variables[0];
    render(
      <ModPreferencesSection
        gameId="gimi"
        preferences={samplePrefs({
          unpersisted_count: 0,
          has_live_mirror: false,
          variables: [{ ...baseVar, is_persisted: true }],
        })}
        isLoading={false}
        isSaving={false}
        onSave={vi.fn()}
        onResetDefaults={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.more_actions' }));
    expect(
      screen.getByRole('menuitem', { name: 'preview:preferences.swaplock_btn' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: 'preview:preferences.scan_all_btn' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: 'preview:preferences.save_looks_btn' }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: /live_mirror_btn/i })).not.toBeInTheDocument();
  });

  it('hides low-level stash and live mirror menu items, dims inactive conditions, and scopes duplicate bundle vars', async () => {
    const onSaveAsDefault = vi.fn().mockResolvedValue(undefined);

    const baseVar = samplePrefs().variables[0];
    render(
      <ModPreferencesSection
        gameId="gimi"
        preferences={samplePrefs({
          has_stash: true,
          has_live_mirror: true,
          key_cycles: [
            {
              section_name: 'KeyAlt',
              display_label: 'Alt Outfit',
              key: 'J',
              back: null,
              binding_type: 'cycle',
              is_disable_binding: false,
              value_summary: '0 / 1',
              is_condition_met: false,
            },
          ],
          variables: [
            { ...baseVar, ini_rel_path: 'a/skin.ini' },
            { ...baseVar, ini_rel_path: 'b/skin.ini' },
          ],
        })}
        isLoading={false}
        isSaving={false}
        onSave={vi.fn()}
        onSaveAsDefault={onSaveAsDefault}
        onResetDefaults={vi.fn()}
        onPurgeOrphans={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.more_actions' }));
    expect(
      screen.getByRole('menuitem', { name: 'preview:preferences.swaplock_btn' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: 'preview:preferences.stash_btn' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: 'preview:preferences.restore_stash_btn' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: /preview:preferences\.live_mirror_btn/i }),
    ).not.toBeInTheDocument();

    // Inactive keybind row is dimmed.
    expect(screen.getByText('Alt Outfit').closest('div')).toHaveClass('opacity-45');

    // Editing first bundle variable scopes save entry to `a/skin.ini::$outfit`.
    const selects = screen.getAllByLabelText('outfit');
    expect(selects).toHaveLength(2);
    fireEvent.change(selects[0], { target: { value: '1' } });
    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.save_default' }));
    await waitFor(() =>
      expect(onSaveAsDefault).toHaveBeenCalledWith([
        { key: 'a/skin.ini::$outfit', value: '1' },
        { key: 'b/skin.ini::$outfit', value: '0' },
      ]),
    );
  });
});
