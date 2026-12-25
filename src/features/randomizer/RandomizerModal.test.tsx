import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '../../tests/testing/test-utils';
import RandomizerModal from './RandomizerModal';

vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: (path: string) => path,
  invoke: vi.fn(),
}));

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (key: string, vars?: Record<string, unknown>) => {
      const messages: Record<string, string> = {
        'randomizer.title': 'Randomizer',
        'randomizer.desc': 'Pick random mods',
        'randomizer.consulting': 'Consulting the RNG Gods...',
        'randomizer.deselect_all': 'Deselect All',
        'randomizer.select_all': 'Select All',
        'randomizer.reroll': 'Reroll All',
        'randomizer.roll': 'Roll Luck',
        'randomizer.no_eligible': 'No eligible character mods found',
        'randomizer.empty_desc': 'No results yet',
        'randomizer.scope_title': 'Roll scope',
        'randomizer.scope_character': 'Character',
        'randomizer.scope_weapon': 'Weapon',
        'randomizer.scope_ui': 'UI',
        'randomizer.scope_other': 'Other',
        'randomizer.scope_unclassified': 'Unclassified',
        'randomizer.scope_required': 'Select a scope',
        'randomizer.backup_enabled': 'Backup currently active mods to a new Collection',
        'randomizer.backup_unavailable': 'There are no active mods to back up.',
        'randomizer.backup_name_placeholder': 'Collection name',
        'randomizer.backup_created': `Created ${String(vars?.name)}`,
        'randomizer.backup_reused': `Reused ${String(vars?.name)}`,
        'randomizer.review_title': 'Changes to apply',
        'randomizer.reviewing': 'Reviewing...',
        'randomizer.keep_current': 'Keep current',
        'randomizer.keeping_current': 'Keeping current',
        'randomizer.include_vanilla': 'Allow Vanilla chance',
        'randomizer.vanilla_name': 'Vanilla (Disable active mods)',
        'common:actions.close': 'Close',
      };
      if (key === 'randomizer.selection_status') {
        return `${String(vars?.selected)} of ${String(vars?.total)} selected`;
      }
      if (key === 'randomizer.apply') return `Apply (${String(vars?.count)})`;
      if (key === 'randomizer.review_changes') return `Review changes (${String(vars?.count)})`;
      if (key === 'randomizer.confirm_apply') return `Confirm & Apply (${String(vars?.count)})`;
      if (key === 'randomizer.review_vanilla') {
        return `reset to Vanilla (disable ${String(vars?.count)})`;
      }
      if (key === 'randomizer.applying') return 'Applying...';
      return messages[key] ?? key;
    },
  }),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: { success: vi.fn() },
}));

import { invoke } from '@tauri-apps/api/core';
import { toast } from '@/shared/ui/toast';

const proposals = [
  {
    object_id: 'obj-1',
    object_name: 'Hu Tao',
    object_type: 'Character',
    mode: 'exclusive',
    is_safe: true,
    active_mod_names: [],
    mod_id: 'mod-a',
    name: 'Hu Tao Galaxy Skin',
    thumbnail_path: null,
    folder_path: 'E:/Mods/Hu Tao Galaxy',
    is_vanilla: false,
  },
  {
    object_id: 'obj-2',
    object_name: 'Kazuha',
    object_type: 'Character',
    mode: 'exclusive',
    is_safe: true,
    active_mod_names: [],
    mod_id: 'mod-b',
    name: 'Kazuha Samurai Skin',
    thumbnail_path: null,
    folder_path: 'E:/Mods/Kazuha Samurai',
    is_vanilla: false,
  },
];

const activeRuntime = {
  is_dirty: true,
  current_mods: [{ folder_path: 'E:/Mods/Old active mod' }],
};
const emptyRuntime = { is_dirty: false, current_mods: [] };

function previewResponse() {
  return {
    fingerprint: 'preview-1',
    enable_count: 2,
    disable_count: 0,
    unsafe_mod_names: [],
    runtime_conflicts: [],
    items: proposals.map((proposal) => ({
      object_id: proposal.object_id,
      object_name: proposal.object_name,
      object_type: proposal.object_type,
      mode: proposal.mode,
      selected_mod_name: proposal.name,
      selected_mod_id: proposal.mod_id,
      active_mod_names: proposal.active_mod_names,
      disable_count: 0,
      is_vanilla: false,
    })),
  };
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function mockCommands(runtime = activeRuntime) {
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === 'suggest_random_mods') return Promise.resolve(proposals);
    if (command === 'get_collection_runtime_state') return Promise.resolve(runtime);
    if (command === 'preview_randomized_loadout') return Promise.resolve(previewResponse());
    if (command === 'apply_randomized_loadout') {
      return Promise.resolve({
        impact: { rewrites: [], cleared_selection_paths: [], refresh_scopes: [] },
        backup: { collection_id: 'backup-1', collection_name: 'Backup', reused: false },
        sync_warning: null,
      });
    }
    return Promise.resolve(null);
  });
}

async function reviewAndApply() {
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: /review changes/i }));
  });
  await screen.findByText('Changes to apply');
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: /confirm.*apply/i }));
  });
}

async function rollRandomizer() {
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: /roll luck/i }));
  });
}

describe('RandomizerModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    HTMLDialogElement.prototype.showModal = vi.fn(function (this: HTMLDialogElement) {
      this.open = true;
    });
    HTMLDialogElement.prototype.close = vi.fn();
    mockCommands();
  });

  it('waits for Roll and sends the selected scope with safety and history', async () => {
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);

    expect(
      vi.mocked(invoke).mock.calls.some(([command]) => command === 'suggest_random_mods'),
    ).toBe(false);
    expect(screen.getByRole('button', { name: /roll luck/i })).toHaveClass('btn-primary');
    expect(screen.queryByRole('button', { name: /review changes/i })).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Character' })).toBeChecked();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Weapon' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Unclassified' }));

    await rollRandomizer();

    expect(invoke).toHaveBeenCalledWith('suggest_random_mods', {
      input: {
        game_id: 'g-1',
        safety_filter: 'all',
        scope: { categories: ['Character', 'Weapon'], include_unclassified: true },
        recent_mod_ids_by_object: {},
        excluded_object_ids: [],
        include_vanilla_chance: false,
      },
    });

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /reroll all/i }));
    });

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('suggest_random_mods', {
        input: expect.objectContaining({
          scope: { categories: ['Character', 'Weapon'], include_unclassified: true },
          recent_mod_ids_by_object: { 'obj-1': ['mod-a'], 'obj-2': ['mod-b'] },
          excluded_object_ids: [],
        }),
      });
    });
  });

  it('enables backup by default and pre-fills an editable name', async () => {
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);

    await rollRandomizer();
    await waitFor(() => expect(screen.getByText('Hu Tao Galaxy Skin')).toBeInTheDocument());
    expect(screen.getByRole('checkbox', { name: /backup currently active mods/i })).toBeChecked();
    expect(
      screen.getByDisplayValue(/^Backup before shuffle \d{4}-\d{2}-\d{2} \d{2}:\d{2}$/),
    ).toBeEnabled();
  });

  it('hides backup when the current runtime has already been saved', async () => {
    mockCommands(emptyRuntime);
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);

    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');
    expect(
      screen.queryByRole('checkbox', { name: /backup currently active mods/i }),
    ).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText('Collection name')).not.toBeInTheDocument();
  });

  it('applies without backup when there are no active mods', async () => {
    mockCommands(emptyRuntime);
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');

    await reviewAndApply();

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('apply_randomized_loadout', {
        input: expect.objectContaining({ backup: null }),
      });
    });
  });

  it('validates a required backup name before Apply', async () => {
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    const name = await screen.findByDisplayValue(/^Backup before shuffle/);
    fireEvent.change(name, { target: { value: '   ' } });

    expect(screen.getByRole('button', { name: /review changes/i })).toBeDisabled();
  });

  it('applies all selected mods as one batch and reports a created backup', async () => {
    const onClose = vi.fn();
    render(<RandomizerModal open onClose={onClose} gameId="g-1" />);
    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');
    const name = await screen.findByDisplayValue(/^Backup before shuffle/);
    fireEvent.change(name, { target: { value: 'Before gacha' } });

    await reviewAndApply();

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('apply_randomized_loadout', {
        input: {
          game_id: 'g-1',
          mod_ids: ['mod-a', 'mod-b'],
          safety_filter: 'all',
          scope: { categories: ['Character'], include_unclassified: false },
          preview_fingerprint: 'preview-1',
          backup: { collection_name: 'Before gacha' },
          vanilla_object_ids: [],
        },
      });
      expect(toast.success).toHaveBeenCalledWith('Created Backup');
      expect(onClose).toHaveBeenCalledOnce();
    });
  });

  it('reports when an identical backup Collection was reused', async () => {
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(proposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(activeRuntime);
      if (command === 'preview_randomized_loadout') return Promise.resolve(previewResponse());
      if (command === 'apply_randomized_loadout') {
        return Promise.resolve({
          impact: { rewrites: [], cleared_selection_paths: [], refresh_scopes: [] },
          backup: { collection_id: 'backup-1', collection_name: 'Existing backup', reused: true },
          sync_warning: null,
        });
      }
      return Promise.resolve(null);
    });
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');

    await reviewAndApply();

    await waitFor(() => {
      expect(toast.success).toHaveBeenCalledWith('Reused Existing backup');
    });
  });

  it('keeps the modal open if the atomic batch fails', async () => {
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(proposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(activeRuntime);
      if (command === 'preview_randomized_loadout') return Promise.resolve(previewResponse());
      if (command === 'apply_randomized_loadout') return Promise.reject(new Error('Rename failed'));
      return Promise.resolve(null);
    });
    const onClose = vi.fn();
    render(<RandomizerModal open onClose={onClose} gameId="g-1" />);
    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');

    await reviewAndApply();

    await waitFor(() => expect(screen.getByText('Rename failed')).toBeInTheDocument());
    expect(onClose).not.toHaveBeenCalled();
  });

  it('clears a rolled recommendation when the scope changes', async () => {
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    await screen.findByText('Hu Tao Galaxy Skin');

    fireEvent.click(screen.getByRole('checkbox', { name: 'Weapon' }));

    await waitFor(() => {
      expect(screen.queryByText('Hu Tao Galaxy Skin')).not.toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /review changes/i })).not.toBeInTheDocument();
    });
  });

  it.each(['Select All', 'row selection'])(
    'keeps locked objects out of %s, review and apply',
    async (selection) => {
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'suggest_random_mods') {
          return Promise.resolve([
            { ...proposals[0], active_mod_names: ['Current Hu Tao'] },
            proposals[1],
          ]);
        }
        if (command === 'get_collection_runtime_state') return Promise.resolve(emptyRuntime);
        if (command === 'preview_randomized_loadout') return Promise.resolve(previewResponse());
        if (command === 'apply_randomized_loadout') {
          return Promise.resolve({
            impact: { rewrites: [], cleared_selection_paths: [], refresh_scopes: [] },
            backup: null,
            sync_warning: null,
          });
        }
        return Promise.resolve(null);
      });
      render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
      await rollRandomizer();
      fireEvent.click(screen.getByRole('button', { name: 'Keep current' }));
      if (selection === 'Select All') {
        fireEvent.click(screen.getByText('Kazuha Samurai Skin'));
        fireEvent.click(screen.getByRole('button', { name: 'Select All' }));
      } else {
        fireEvent.click(screen.getByText('Hu Tao Galaxy Skin'));
      }

      expect(screen.getByRole('button', { name: 'Keeping current' })).toBeInTheDocument();
      expect(screen.getByText('1 of 2 selected')).toBeInTheDocument();
      await reviewAndApply();

      expect(invoke).toHaveBeenCalledWith('preview_randomized_loadout', {
        input: expect.objectContaining({ mod_ids: ['mod-b'] }),
      });
      expect(invoke).toHaveBeenCalledWith('apply_randomized_loadout', {
        input: expect.objectContaining({ mod_ids: ['mod-b'] }),
      });
    },
  );

  it.each(['selection', 'backup name', 'backup toggle', 'reroll'])(
    'settles a pending review when %s invalidates it',
    async (change) => {
      const pendingPreview = createDeferred<ReturnType<typeof previewResponse>>();
      vi.mocked(invoke).mockImplementation((command) => {
        if (command === 'suggest_random_mods') return Promise.resolve(proposals);
        if (command === 'get_collection_runtime_state') return Promise.resolve(activeRuntime);
        if (command === 'preview_randomized_loadout') return pendingPreview.promise;
        return Promise.resolve(null);
      });
      render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
      await rollRandomizer();
      fireEvent.click(screen.getByRole('button', { name: /review changes/i }));
      expect(screen.getByRole('button', { name: 'Reviewing...' })).toBeDisabled();

      await act(async () => {
        if (change === 'selection') fireEvent.click(screen.getByText('Hu Tao Galaxy Skin'));
        if (change === 'backup name') {
          fireEvent.change(screen.getByDisplayValue(/^Backup before shuffle/), {
            target: { value: 'Changed backup' },
          });
        }
        if (change === 'backup toggle') {
          fireEvent.click(screen.getByRole('checkbox', { name: /backup currently active/i }));
        }
        if (change === 'reroll') {
          fireEvent.click(screen.getByRole('button', { name: 'Reroll All' }));
        }
      });
      expect(screen.getByRole('button', { name: /review changes/i })).toBeEnabled();

      await act(async () => pendingPreview.resolve(previewResponse()));
      expect(screen.queryByText('Changes to apply')).not.toBeInTheDocument();
    },
  );

  it('does not let an invalidated review settle a newer request', async () => {
    const firstPreview = createDeferred<ReturnType<typeof previewResponse>>();
    const secondPreview = createDeferred<ReturnType<typeof previewResponse>>();
    let previewCount = 0;
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(proposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(emptyRuntime);
      if (command === 'preview_randomized_loadout') {
        return ++previewCount === 1 ? firstPreview.promise : secondPreview.promise;
      }
      return Promise.resolve(null);
    });
    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    fireEvent.click(screen.getByRole('button', { name: /review changes/i }));
    fireEvent.click(screen.getByText('Hu Tao Galaxy Skin'));
    fireEvent.click(screen.getByRole('button', { name: /review changes/i }));

    await act(async () => firstPreview.resolve(previewResponse()));
    expect(screen.getByRole('button', { name: 'Reviewing...' })).toBeDisabled();
    expect(screen.queryByText('Changes to apply')).not.toBeInTheDocument();

    await act(async () => secondPreview.resolve(previewResponse()));
    expect(screen.getByText('Changes to apply')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Confirm & Apply (1)' })).toBeEnabled();
  });

  it('ignores a previous session review while the new game review is pending', async () => {
    const firstPreview = createDeferred<ReturnType<typeof previewResponse>>();
    const secondPreview = createDeferred<ReturnType<typeof previewResponse>>();
    let previewCount = 0;
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(proposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(emptyRuntime);
      if (command === 'preview_randomized_loadout') {
        return ++previewCount === 1 ? firstPreview.promise : secondPreview.promise;
      }
      return Promise.resolve(null);
    });
    const { rerender } = render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();
    fireEvent.click(screen.getByRole('button', { name: /review changes/i }));
    rerender(<RandomizerModal open onClose={vi.fn()} gameId="g-2" />);
    await rollRandomizer();
    fireEvent.click(screen.getByRole('button', { name: /review changes/i }));

    await act(async () => firstPreview.resolve(previewResponse()));
    expect(screen.getByRole('button', { name: 'Reviewing...' })).toBeDisabled();
    expect(screen.queryByText('Changes to apply')).not.toBeInTheDocument();

    await act(async () => secondPreview.resolve(previewResponse()));
    expect(screen.getByText('Changes to apply')).toBeInTheDocument();
  });

  it('requires a non-empty scope before Roll', async () => {
    await act(async () => {
      render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    });

    fireEvent.click(screen.getByRole('checkbox', { name: 'Character' }));

    expect(screen.getByText('Select a scope')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /roll luck/i })).toBeDisabled();
  });

  it('supports rolling and applying Vanilla proposals via vanilla_object_ids', async () => {
    const vanillaProposals = [
      {
        object_id: 'obj-1',
        object_name: 'Hu Tao',
        object_type: 'Character',
        mode: 'exclusive',
        is_safe: true,
        active_mod_names: ['Old Skin'],
        mod_id: 'vanilla:obj-1',
        name: 'Vanilla',
        thumbnail_path: null,
        folder_path: '',
        is_vanilla: true,
      },
      proposals[1],
    ];
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(vanillaProposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(emptyRuntime);
      if (command === 'preview_randomized_loadout') {
        return Promise.resolve({
          fingerprint: 'preview-vanilla',
          enable_count: 1,
          disable_count: 1,
          unsafe_mod_names: [],
          runtime_conflicts: [],
          items: [
            {
              object_id: 'obj-1',
              object_name: 'Hu Tao',
              object_type: 'Character',
              mode: 'exclusive',
              selected_mod_name: 'Vanilla',
              selected_mod_id: 'vanilla:obj-1',
              active_mod_names: ['Old Skin'],
              disable_count: 1,
              is_vanilla: true,
            },
            {
              object_id: 'obj-2',
              object_name: 'Kazuha',
              object_type: 'Character',
              mode: 'exclusive',
              selected_mod_name: 'Kazuha Samurai Skin',
              selected_mod_id: 'mod-b',
              active_mod_names: [],
              disable_count: 0,
              is_vanilla: false,
            },
          ],
        });
      }
      if (command === 'apply_randomized_loadout') {
        return Promise.resolve({
          impact: { rewrites: [], cleared_selection_paths: [], refresh_scopes: [] },
          backup: null,
          sync_warning: null,
        });
      }
      return Promise.resolve(null);
    });

    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    fireEvent.click(screen.getByRole('checkbox', { name: 'Allow Vanilla chance' }));
    await rollRandomizer();

    expect(invoke).toHaveBeenCalledWith('suggest_random_mods', {
      input: expect.objectContaining({ include_vanilla_chance: true }),
    });
    expect(screen.getByText('Vanilla (Disable active mods)')).toBeInTheDocument();

    await reviewAndApply();
    expect(screen.getByText(/reset to Vanilla \(disable 1\)/i)).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith('preview_randomized_loadout', {
      input: expect.objectContaining({
        mod_ids: ['mod-b'],
        vanilla_object_ids: ['obj-1'],
      }),
    });
    expect(invoke).toHaveBeenCalledWith('apply_randomized_loadout', {
      input: expect.objectContaining({
        mod_ids: ['mod-b'],
        vanilla_object_ids: ['obj-1'],
        preview_fingerprint: 'preview-vanilla',
      }),
    });
  });

  it('tracks Keep current independently per (object_id, target_skin) slot', async () => {
    const multiSlotProposals = [
      {
        object_id: 'obj-amber',
        object_name: 'Amber',
        object_type: 'Character',
        mode: 'exclusive',
        is_safe: true,
        active_mod_names: ['Old Default Mod'],
        mod_id: 'mod-default',
        name: 'Amber Default Skin Mod',
        thumbnail_path: null,
        folder_path: 'E:/Mods/Amber Default',
        is_vanilla: false,
        target_skin: 'Default',
      },
      {
        object_id: 'obj-amber',
        object_name: 'Amber',
        object_type: 'Character',
        mode: 'exclusive',
        is_safe: true,
        active_mod_names: ['Old Outrider Mod'],
        mod_id: 'mod-outrider',
        name: 'Amber Outrider Skin Mod',
        thumbnail_path: null,
        folder_path: 'E:/Mods/Amber Outrider',
        is_vanilla: false,
        target_skin: '100% Outrider',
      },
    ];
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === 'suggest_random_mods') return Promise.resolve(multiSlotProposals);
      if (command === 'get_collection_runtime_state') return Promise.resolve(emptyRuntime);
      if (command === 'preview_randomized_loadout') {
        return Promise.resolve({
          fingerprint: 'preview-multislot',
          enable_count: 1,
          disable_count: 1,
          unsafe_mod_names: [],
          runtime_conflicts: [],
          items: [
            {
              object_id: 'obj-amber',
              object_name: 'Amber',
              object_type: 'Character',
              mode: 'exclusive',
              selected_mod_name: 'Amber Outrider Skin Mod',
              selected_mod_id: 'mod-outrider',
              active_mod_names: ['Old Outrider Mod'],
              disable_count: 1,
              is_vanilla: false,
              target_skin: '100% Outrider',
            },
          ],
        });
      }
      return Promise.resolve(null);
    });

    render(<RandomizerModal open onClose={vi.fn()} gameId="g-1" />);
    await rollRandomizer();

    expect(screen.getByText('Default')).toBeInTheDocument();
    expect(screen.getByText('100% Outrider')).toBeInTheDocument();

    const keepButtons = screen.getAllByRole('button', { name: 'Keep current' });
    expect(keepButtons).toHaveLength(2);
    fireEvent.click(keepButtons[0]!);

    expect(screen.getAllByRole('button', { name: 'Keeping current' })).toHaveLength(1);
    expect(screen.getAllByRole('button', { name: 'Keep current' })).toHaveLength(1);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /review changes/i }));
    });
    expect(invoke).toHaveBeenCalledWith('preview_randomized_loadout', {
      input: expect.objectContaining({ mod_ids: ['mod-outrider'] }),
    });
  });
});
