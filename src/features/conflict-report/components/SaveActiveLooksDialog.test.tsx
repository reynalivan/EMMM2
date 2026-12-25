import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SaveActiveLooksDialog } from './SaveActiveLooksDialog';

vi.unmock('@tanstack/react-query');

const mockScan = vi.fn();
const mockSaveAll = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    scanActiveModsSaveDiffCmd: (...args: unknown[]) => mockScan(...args),
    saveAllActiveModsPreferencesCmd: (...args: unknown[]) => mockSaveAll(...args),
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

function renderDialog(open: boolean, gameId: string | null = 'zzmi', onClose = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    onClose,
    ...render(
      <QueryClientProvider client={client}>
        <SaveActiveLooksDialog open={open} gameId={gameId} onClose={onClose} />
      </QueryClientProvider>,
    ),
  };
}

describe('SaveActiveLooksDialog', () => {
  beforeEach(() => {
    mockScan.mockReset();
    mockSaveAll.mockReset();
  });

  it('displays active variable diffs and saves all changes on confirm', async () => {
    mockScan.mockResolvedValue({
      scanned_mods: 6,
      affected_mods: 1,
      changed_vars: 2,
      updated_files: 0,
      updated_vars: 0,
      skipped_files: [],
      diffs: [
        {
          mod_name: 'Trigger/Bunny',
          ini_rel_path: 'banji.ini',
          var_name: '$swapkey0',
          old_value: '0',
          new_value: '1',
        },
        {
          mod_name: 'Trigger/Bunny',
          ini_rel_path: 'banji.ini',
          var_name: '$swapkey2',
          old_value: '0',
          new_value: '1',
        },
      ],
    });
    mockSaveAll.mockResolvedValue({
      scanned_mods: 6,
      affected_mods: 1,
      changed_vars: 2,
      updated_files: 1,
      updated_vars: 2,
      skipped_files: [],
      diffs: [],
    });

    const { onClose } = renderDialog(true, 'zzmi');
    await waitFor(() => expect(mockScan).toHaveBeenCalledWith('zzmi', null));
    expect(
      await screen.findByText('preview:preferences.save_looks_summary:mods=1,vars=2'),
    ).toBeInTheDocument();
    expect(screen.getByText('$swapkey0')).toHaveAttribute('title', 'banji.ini');

    fireEvent.click(
      screen.getByRole('button', { name: 'preview:preferences.save_looks_apply_btn' }),
    );
    await waitFor(() => expect(mockSaveAll).toHaveBeenCalledWith('zzmi', null));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('passes collectionId and renders collection-scoped title when provided', async () => {
    mockScan.mockResolvedValue({
      scanned_mods: 2,
      affected_mods: 0,
      changed_vars: 0,
      updated_files: 0,
      updated_vars: 0,
      skipped_files: [],
      diffs: [],
    });

    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <SaveActiveLooksDialog
          open
          gameId="zzmi"
          collectionId="col-combat"
          collectionName="Combat Team"
          onClose={vi.fn()}
        />
      </QueryClientProvider>,
    );

    await waitFor(() => expect(mockScan).toHaveBeenCalledWith('zzmi', 'col-combat'));
    expect(
      screen.getByText('preview:preferences.save_looks_title_collection:name=Combat Team'),
    ).toBeInTheDocument();
    expect(screen.getByText('preview:preferences.save_looks_empty_tip')).toBeInTheDocument();
  });
});
