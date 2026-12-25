import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import PrivacyTab from './PrivacyTab';

const mocks = vi.hoisted(() => ({
  saveSettingsAsync: vi.fn(),
  addToast: vi.fn(),
  toggleRuntimeSafeMode: vi.fn(),
  queryClient: { invalidateQueries: vi.fn() },
  settings: {
    revision: 1,
    active_game_id: 'game-1',
    safety: {
      keywords: ['nsfw', 'lewd'],
      runtime_safe_mode_by_game: { 'game-1': true },
    },
  },
}));

vi.mock('@tanstack/react-query', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-query')>();
  return {
    ...actual,
    useQueryClient: () => mocks.queryClient,
  };
});

vi.mock('@/features/workspace-runtime', () => ({
  getFolderConflictResolveLabel: () => 'Resolve',
  isFolderConflictMutationError: (error: unknown) =>
    String(error).includes('Resolve folder name conflicts affecting this mod before modifying it'),
  openFolderConflictsForGame: vi.fn(),
}));

vi.mock('@/shared/lib/safeModeToggle', () => ({
  toggleRuntimeSafeMode: (...args: unknown[]) => mocks.toggleRuntimeSafeMode(...args),
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    settings: mocks.settings,
    saveSettingsAsync: mocks.saveSettingsAsync,
  }),
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector: (state: { addToast: typeof mocks.addToast }) => unknown) =>
    selector({ addToast: mocks.addToast }),
}));

describe('PrivacyTab', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.saveSettingsAsync.mockResolvedValue(undefined);
    mocks.toggleRuntimeSafeMode.mockResolvedValue(false);
  });

  it('normalizes and adds a new keyword without wiping per-game safe mode map', async () => {
    render(<PrivacyTab />);

    const input = screen.getByPlaceholderText('e.g. skin, lewd, bikini');
    fireEvent.change(input, { target: { value: '  CustomTag  ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add Keyword' }));

    await waitFor(() => {
      expect(mocks.saveSettingsAsync).toHaveBeenCalledWith({
        ...mocks.settings,
        safety: {
          keywords: ['nsfw', 'lewd', 'customtag'],
          runtime_safe_mode_by_game: { 'game-1': true },
        },
      });
    });
  });

  it('does not render a redundant Safe Mode toggle inside Privacy settings', () => {
    render(<PrivacyTab />);
    expect(screen.queryByRole('button', { name: /Safe Mode/i })).not.toBeInTheDocument();
  });

  it('warns on duplicate keywords without saving', () => {
    render(<PrivacyTab />);

    const input = screen.getByPlaceholderText('e.g. skin, lewd, bikini');
    fireEvent.change(input, { target: { value: 'NSFW' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add Keyword' }));

    expect(mocks.addToast).toHaveBeenCalledWith('warning', expect.any(String));
    expect(mocks.saveSettingsAsync).not.toHaveBeenCalled();
  });

  it('removes an existing keyword and toasts on save failure', async () => {
    mocks.saveSettingsAsync.mockRejectedValueOnce(new Error('save failed'));
    render(<PrivacyTab />);

    fireEvent.click(screen.getByRole('button', { name: 'Remove nsfw' }));

    await waitFor(() => {
      expect(mocks.addToast).toHaveBeenCalledWith('error', expect.stringContaining('save failed'));
    });
  });
});
