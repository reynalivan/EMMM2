import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import ObjectRowItem from './ObjectRowItem';
import type { WorkspaceCapabilities, WorkspaceObjectNode } from '@/entities/workspace';

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string>) => {
      if (key === 'item.matched_alias' && values?.alias) {
        return `Matched: ${values.alias}`;
      }
      if (key === 'item.disabled_overlay') {
        return 'Disabled';
      }
      if (key === 'item.conflict_tooltip') {
        return 'Conflict';
      }
      return key;
    },
  }),
}));

const mockUseSettings = vi.fn(() => ({ settings: undefined as unknown }));
vi.mock('@/entities/settings', () => ({
  useSettings: () => mockUseSettings(),
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({
    activeGame: {
      id: 'game-1',
      mod_path: 'E:/Mods',
    },
  }),
}));

vi.mock('@/entities/mod', () => ({
  useThumbnail: () => ({
    data: null,
  }),
}));

const baseObject: WorkspaceObjectNode = {
  id: 'obj-1',
  name: 'Albedo',
  display_name: 'Albedo',
  is_registered: true,
  node_kind: 'object',
  display_mode: 'unknown',
  type_chip: null,
  folder_path: 'Albedo',
  matched_entry_key: null,
  matched_alias_name: null,
  matched_confidence: null,
  matched_reason: null,
  matched_source: null,
  object_type: 'Character',
  randomizer_mode: null,
  sub_category: null,
  status: 1,
  created_at: null,
  mod_count: 10,
  enabled_count: 2,
  safe_mod_count: 10,
  unsafe_mod_count: 0,
  unclassified_mod_count: 0,
  available_update_count: 0,
  thumbnail_path: null,
  is_pinned: false,
  is_auto_sync: false,
  is_object_disabled: false,
  has_naming_conflict: false,
  is_effectively_active: true,
  inactive_reason: null,
  warning_state: 'none',
  primary_warning: null,
  switch_state: 'enabled',
  switch_reason: null,
  switch_policy_key: 'object',
  capabilities: {
    can_toggle: true,
    can_rename: true,
    can_delete: true,
    can_move: false,
    can_toggle_safe: false,
    can_sync: true,
    can_enable_only_this: false,
    can_pin: true,
    can_edit_metadata: true,
    can_reveal_in_explorer: true,
    can_move_category: true,
    can_open_in_explorer: true,
  } satisfies WorkspaceCapabilities,
  metadata: '{}',
  tags: '[]',
  hash_db: null,
  custom_skins: null,
  active_mod_paths: null,
};

describe('ObjectRowItem', () => {
  it('shows the optimistic switch state without a loading spinner', () => {
    render(
      <ObjectRowItem
        obj={baseObject}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
        isSwitchPending
        pendingDesiredEnabled={false}
      />,
    );

    expect(screen.getByText('common:status.disabled')).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Albedo/ })).toHaveAttribute('aria-busy', 'true');
  });

  it('renders a combined active and total mod count badge', () => {
    render(
      <ObjectRowItem obj={baseObject} isSelected={false} isMobile={false} onClick={vi.fn()} />,
    );

    expect(screen.getByText('2/10')).toBeInTheDocument();
  });

  it('shows a muted 0 count when the object has no terminal mods', () => {
    render(
      <ObjectRowItem
        obj={{
          ...baseObject,
          mod_count: 0,
          enabled_count: 0,
        }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.queryByText('0/0')).not.toBeInTheDocument();
    expect(screen.getByText('0').className).toContain('text-base-content/25');
  });

  it('shows green active status for one or multiple non-conflicting mods and red pill on conflict', () => {
    const { rerender } = render(
      <ObjectRowItem
        obj={{ ...baseObject, enabled_count: 2, mod_count: 3 }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.getByText('2/3').className).toContain('text-success');

    rerender(
      <ObjectRowItem
        obj={{ ...baseObject, enabled_count: 2, mod_count: 3 }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
        hasHashConflict
      />,
    );

    const conflictBadge = screen.getByText('2/3');
    expect(conflictBadge.className).toContain('text-error');
    expect(conflictBadge.className).toContain('bg-error/15');
  });

  it('updates visible row fields when the object props change', () => {
    const { rerender } = render(
      <ObjectRowItem obj={baseObject} isSelected={false} isMobile={false} onClick={vi.fn()} />,
    );

    rerender(
      <ObjectRowItem
        obj={{
          ...baseObject,
          name: 'Albedo Prime',
          folder_path: 'DISABLED Albedo',
          is_object_disabled: true,
          enabled_count: 1,
          mod_count: 3,
        }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.getByText('Albedo Prime')).toBeInTheDocument();
    expect(screen.getByText('1/3')).toBeInTheDocument();
    expect(screen.getByTestId('power-off-overlay')).toBeInTheDocument();
  });

  it('dims inactive rows when they have zero active mods', () => {
    render(
      <ObjectRowItem
        obj={{
          ...baseObject,
          enabled_count: 0,
          mod_count: 3,
          is_effectively_active: false,
          inactive_reason: null,
        }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    const row = screen.getByRole('button');
    expect(row.className).toContain('bg-base-200/25');
    expect(screen.getByText('0/3').className).toContain('bg-base-300/35');
  });

  it('renders available update badge when available_update_count is greater than zero', () => {
    render(
      <ObjectRowItem
        obj={{ ...baseObject, available_update_count: 2 }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    const indicator = screen.getByTestId('object-update-indicator');
    expect(indicator).toHaveTextContent('2');
  });

  it('re-renders the update badge when only available_update_count changes', () => {
    const { rerender } = render(
      <ObjectRowItem
        obj={{ ...baseObject, available_update_count: 0 }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.queryByTestId('object-update-indicator')).not.toBeInTheDocument();

    rerender(
      <ObjectRowItem
        obj={{ ...baseObject, available_update_count: 3 }}
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.getByTestId('object-update-indicator')).toHaveTextContent('3');
  });

  it('re-renders when unsafe_mod_count or unclassified_mod_count changes under Safe Mode', () => {
    mockUseSettings.mockReturnValue({
      settings: { safety: { runtime_safe_mode_by_game: { 'game-1': true } } },
    });
    const baseSafeObj: WorkspaceObjectNode = {
      ...baseObject,
      thumbnail_path: 'E:/Mods/Albedo/preview.png',
      unsafe_mod_count: 0,
      unclassified_mod_count: 0,
    };

    const { rerender } = render(
      <ObjectRowItem
        obj={baseSafeObj}
        activeGameId="game-1"
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );

    expect(screen.getByAltText('Albedo').className).not.toContain('blur-md');

    rerender(
      <ObjectRowItem
        obj={{ ...baseSafeObj, unsafe_mod_count: 1 }}
        activeGameId="game-1"
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );
    expect(screen.getByAltText('Albedo').className).toContain('blur-md');

    rerender(
      <ObjectRowItem
        obj={{ ...baseSafeObj, unsafe_mod_count: 0, unclassified_mod_count: 2 }}
        activeGameId="game-1"
        isSelected={false}
        isMobile={false}
        onClick={vi.fn()}
      />,
    );
    expect(screen.getByAltText('Albedo').className).toContain('blur-md');

    mockUseSettings.mockReturnValue({ settings: undefined });
  });
});
