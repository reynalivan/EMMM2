import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '../../../tests/testing/test-utils';
import type { ActiveKeyBinding } from '@/entities/settings';
import type { GameConfig } from '@/entities/game';
import { DashboardActivity } from './DashboardActivity';

const mockModThumbnail = vi.fn((_props: Record<string, unknown>) => null);
vi.mock('@/entities/mod', () => ({
  ModThumbnail: (props: Record<string, unknown>) => mockModThumbnail(props),
}));

const activeGame = { id: 'game-1', mod_path: 'E:/Mods' } as GameConfig;

const keybindings: ActiveKeyBinding[] = [
  {
    mod_name: 'Outfit Pack',
    folder_path: 'Characters/Raiden/Outfit Pack',
    object_type: 'Character',
    matched_alias_name: 'Raiden Shogun',
    section_name: 'Outfit',
    key: 'F1',
    back: null,
    control_kind: 'key_binding',
    value_summary: null,
  },
  {
    mod_name: 'Blade Pack',
    folder_path: 'Weapons/Mistsplitter/Blade Pack',
    object_type: 'Weapon',
    matched_alias_name: 'Mistsplitter',
    section_name: 'Blade',
    key: 'F2',
    back: null,
    control_kind: 'key_binding',
    value_summary: null,
  },
];

describe('DashboardActivity active key mappings', () => {
  it('searches by database alias and mod folder path', () => {
    render(
      <DashboardActivity
        activeGame={activeGame}
        keybindings={keybindings}
        keybindingsLoading={false}
        recentMods={[]}
        objectModCounts={[]}
      />,
    );

    const search = screen.getByRole('searchbox', { name: 'Search active key mappings' });

    fireEvent.change(search, { target: { value: 'Shogun' } });
    expect(screen.getAllByText('Outfit Pack').length).toBeGreaterThan(0);
    expect(screen.queryByText('Blade Pack')).not.toBeInTheDocument();

    fireEvent.change(search, { target: { value: 'Mistsplitter' } });
    expect(screen.getAllByText('Blade Pack').length).toBeGreaterThan(0);
    expect(screen.queryByText('Outfit Pack')).not.toBeInTheDocument();
  });

  it('filters by classification and clears filters', () => {
    render(
      <DashboardActivity
        activeGame={activeGame}
        keybindings={keybindings}
        keybindingsLoading={false}
        recentMods={[]}
        objectModCounts={[]}
      />,
    );

    const filter = screen.getByRole('combobox', { name: 'Filter by classification' });
    fireEvent.change(filter, { target: { value: 'Character' } });

    expect(screen.getAllByText('Outfit Pack').length).toBeGreaterThan(0);
    expect(screen.queryByText('Blade Pack')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(screen.getAllByText('Outfit Pack').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Blade Pack').length).toBeGreaterThan(0);
  });

  it('renders Objects with most mods once and resolves object folder thumbnails', () => {
    mockModThumbnail.mockClear();
    render(
      <DashboardActivity
        activeGame={activeGame}
        keybindings={[]}
        keybindingsLoading={false}
        recentMods={[]}
        objectModCounts={[
          {
            object_name: 'Mona',
            thumbnail_path: null,
            folder_path: 'Characters/Mona',
            count: 182,
          },
        ]}
      />,
    );

    expect(screen.getAllByRole('heading', { name: 'Objects with most mods' })).toHaveLength(1);
    expect(screen.getByRole('heading', { name: 'Recently Added' })).toBeInTheDocument();
    expect(mockModThumbnail).toHaveBeenCalledWith(
      expect.objectContaining({
        gameId: 'game-1',
        folderPath: 'E:/Mods/Characters/Mona',
      }),
    );
  });
});
