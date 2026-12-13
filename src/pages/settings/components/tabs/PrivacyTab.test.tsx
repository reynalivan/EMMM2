import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import PrivacyTab from './PrivacyTab';

const mocks = vi.hoisted(() => ({
  saveSettingsAsync: vi.fn(),
  addToast: vi.fn(),
  settings: {
    revision: 1,
    safety: {
      keywords: ['nsfw', 'lewd'],
    },
  },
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
  });

  it('normalizes and adds a new keyword', async () => {
    render(<PrivacyTab />);

    const input = screen.getByPlaceholderText('e.g. skin, lewd, bikini');
    fireEvent.change(input, { target: { value: '  CustomTag  ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add Keyword' }));

    await waitFor(() => {
      expect(mocks.saveSettingsAsync).toHaveBeenCalledWith({
        ...mocks.settings,
        safety: { keywords: ['nsfw', 'lewd', 'customtag'] },
      });
    });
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
