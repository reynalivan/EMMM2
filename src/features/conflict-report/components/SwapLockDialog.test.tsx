import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SwapLockDialog } from './SwapLockDialog';

vi.unmock('@tanstack/react-query');

const mockStatus = vi.fn();
const mockApply = vi.fn();
const mockUnlock = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getSwaplockStatusCmd: (...args: unknown[]) => mockStatus(...args),
    applySwaplockCmd: (...args: unknown[]) => mockApply(...args),
    unlockSwaplockCmd: (...args: unknown[]) => mockUnlock(...args),
  },
}));

vi.mock('react-i18next', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react-i18next')>()),
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string | number> | string) => {
      if (!values || typeof values === 'string') return key;
      const suffix = Object.entries(values)
        .filter(([k]) => k !== 'defaultValue')
        .map(([k, v]) => `${k}=${v}`)
        .join(',');
      return suffix ? `${key}:${suffix}` : key;
    },
  }),
}));

function renderDialog(
  open: boolean,
  gameId: string | null = 'gimi',
  folderPath: string | null = null,
  onClose = vi.fn(),
) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    onClose,
    ...render(
      <QueryClientProvider client={client}>
        <SwapLockDialog open={open} gameId={gameId} folderPath={folderPath} onClose={onClose} />
      </QueryClientProvider>,
    ),
  };
}

describe('SwapLockDialog', () => {
  beforeEach(() => {
    mockStatus.mockReset();
    mockApply.mockReset();
    mockUnlock.mockReset();
  });

  it('loads status, applies gameplay-colliding SwapLock, and supports Unlock', async () => {
    mockStatus.mockResolvedValue({
      helper_exists: true,
      toggle_key: 'VK_OEM_5',
      hud_notice: true,
      locked_mods: 2,
      locked_sections: 5,
      scanned_mods: 8,
      can_hud_notice: true,
      sample_mod_names: ['Charlotte/Cute'],
    });
    mockApply.mockResolvedValue({
      scanned_mods: 8,
      affected_mods: 2,
      updated_files: 2,
      processed_sections: 3,
      already_locked_sections: 5,
      skipped_non_colliding_sections: 4,
      unlocked_sections: 0,
      helper_written: true,
      helper_removed: false,
      mod_names: ['Charlotte/Cute'],
    });
    mockUnlock.mockResolvedValue({
      scanned_mods: 8,
      affected_mods: 2,
      updated_files: 2,
      processed_sections: 0,
      already_locked_sections: 0,
      skipped_non_colliding_sections: 0,
      unlocked_sections: 5,
      helper_written: false,
      helper_removed: true,
      mod_names: ['Charlotte/Cute'],
    });

    const { onClose } = renderDialog(true, 'gimi', null);
    await waitFor(() => expect(mockStatus).toHaveBeenCalledWith('gimi', null, null));
    expect(
      await screen.findByText('preview:preferences.swaplock_status_locked:sections=5,mods=2'),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'F9' }));
    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.swaplock_apply_btn' }));
    await waitFor(() =>
      expect(mockApply).toHaveBeenCalledWith('gimi', null, null, {
        toggle_key: 'F9',
        filter: 'gameplay_colliding',
        hud_notice: true,
      }),
    );
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));

    fireEvent.click(
      screen.getByRole('button', { name: 'preview:preferences.swaplock_unlock_btn' }),
    );
    await waitFor(() => expect(mockUnlock).toHaveBeenCalledWith('gimi', null, null));
  });

  it('scopes SwapLock status and apply to collectionId when provided', async () => {
    mockStatus.mockResolvedValue({
      helper_exists: false,
      toggle_key: 'VK_OEM_5',
      hud_notice: false,
      locked_mods: 0,
      locked_sections: 0,
      scanned_mods: 3,
      can_hud_notice: false,
      sample_mod_names: [],
    });
    mockApply.mockResolvedValue({
      scanned_mods: 3,
      affected_mods: 1,
      updated_files: 1,
      processed_sections: 2,
      already_locked_sections: 0,
      skipped_non_colliding_sections: 1,
      unlocked_sections: 0,
      helper_written: true,
      helper_removed: false,
      mod_names: ['Amber/Combat'],
    });

    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <SwapLockDialog
          open
          gameId="gimi"
          collectionId="col-combat"
          collectionName="Combat Preset"
          onClose={vi.fn()}
        />
      </QueryClientProvider>,
    );

    await waitFor(() => expect(mockStatus).toHaveBeenCalledWith('gimi', null, 'col-combat'));
    expect(
      screen.getByText('preview:preferences.swaplock_title_collection:name=Combat Preset'),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.swaplock_apply_btn' }));
    await waitFor(() =>
      expect(mockApply).toHaveBeenCalledWith('gimi', null, 'col-combat', {
        toggle_key: '\\',
        filter: 'gameplay_colliding',
        hud_notice: false,
      }),
    );
  });
});
