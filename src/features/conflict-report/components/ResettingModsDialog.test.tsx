import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ResettingModsDialog } from './ResettingModsDialog';

vi.unmock('@tanstack/react-query');

const mockScan = vi.fn();
const mockEnableAll = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    scanUnpersistedGameModsCmd: (...args: unknown[]) => mockScan(...args),
    enableAllModsPersistCmd: (...args: unknown[]) => mockEnableAll(...args),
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

function renderDialog(open: boolean, gameId: string | null = 'gimi', onClose = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    onClose,
    ...render(
      <QueryClientProvider client={client}>
        <ResettingModsDialog open={open} gameId={gameId} onClose={onClose} />
      </QueryClientProvider>,
    ),
  };
}

describe('ResettingModsDialog', () => {
  beforeEach(() => {
    mockScan.mockReset();
    mockEnableAll.mockReset();
  });

  it('scans unpersisted game mods on open and applies Fix All when confirmed', async () => {
    mockScan.mockResolvedValue({
      scanned_mods: 5,
      affected_mods: 2,
      unpersisted_vars: 4,
      updated_files: 0,
      updated_vars: 0,
      skipped_files: [],
      mod_names: ['Ayaka/Spring', 'Furina/Dress'],
    });
    mockEnableAll.mockResolvedValue({
      scanned_mods: 5,
      affected_mods: 2,
      unpersisted_vars: 4,
      updated_files: 2,
      updated_vars: 4,
      skipped_files: [],
      mod_names: ['Ayaka/Spring', 'Furina/Dress'],
    });

    const { onClose } = renderDialog(true, 'gimi');

    await waitFor(() => expect(mockScan).toHaveBeenCalledWith('gimi'));
    expect(
      await screen.findByText('preview:preferences.scan_all_summary:mods=2,vars=4'),
    ).toBeInTheDocument();
    expect(screen.getByText(/Ayaka\/Spring/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'preview:preferences.fix_all_btn' }));
    await waitFor(() => expect(mockEnableAll).toHaveBeenCalledWith('gimi'));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });
});
