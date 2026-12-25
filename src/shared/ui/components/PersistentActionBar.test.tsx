import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useActionBarStore } from '@/shared/model/actionBarStore';
import { PersistentActionBar } from './PersistentActionBar';

describe('PersistentActionBar', () => {
  beforeEach(() => {
    useActionBarStore.getState().clearNotices();
  });

  it('dedupes notices by id and executes action without auto-dismissing', async () => {
    const onAction = vi.fn().mockResolvedValue(undefined);
    useActionBarStore.getState().upsertNotice({
      id: 'sync-reload',
      tone: 'warning',
      message: 'Reload required',
      actionLabel: 'Reload',
      onAction,
    });
    useActionBarStore.getState().upsertNotice({
      id: 'sync-reload',
      tone: 'warning',
      message: 'Reload required (updated)',
      actionLabel: 'Reload',
      onAction,
    });

    render(<PersistentActionBar />);
    expect(screen.getAllByText('Reload required (updated)')).toHaveLength(1);

    fireEvent.click(screen.getByRole('button', { name: 'Reload' }));
    await waitFor(() => expect(onAction).toHaveBeenCalledOnce());
    expect(screen.getByText('Reload required (updated)')).toBeInTheDocument();
  });

  it('removes dismissible notice when dismiss button is clicked', () => {
    useActionBarStore.getState().upsertNotice({
      id: 'elevated',
      tone: 'warning',
      message: 'Running as Admin',
      actionLabel: 'Restart',
      onAction: vi.fn(),
      dismissible: true,
    });

    render(<PersistentActionBar />);
    fireEvent.click(screen.getByRole('button', { name: /dismiss/i }));
    expect(screen.queryByText('Running as Admin')).not.toBeInTheDocument();
  });
});
