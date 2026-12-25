import { fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ArchiveCandidateMatchDto, ModUpdateCheckDto } from '@/shared/api/tauri/bindings.gen';
import ModUpdatesSection from './ModUpdatesSection';

const mocks = vi.hoisted(() => ({
  updates: [] as ModUpdateCheckDto[],
  pendingQueue: [] as Array<{ queue_id: string; mod_name: string; file_id: number }> | null,
  matches: [] as ArchiveCandidateMatchDto[],
  checkMutate: vi.fn(),
  dismissMutate: vi.fn(),
  downloadMutate: vi.fn(),
  cancelPendingMutate: vi.fn(),
  matchUpdateCandidates: vi.fn(),
}));

vi.mock('react-i18next', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react-i18next')>()),
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts?.count !== undefined ? `${key}:${String(opts.count)}` : key,
  }),
}));

vi.mock('@/entities/mod', () => ({
  CarryoverOptionsControl: () => null,
  DEFAULT_UPDATE_CARRYOVER: {
    preserve_info_json: true,
    preserve_custom_preview: true,
    preserve_ini_keybinds: true,
  },
  modUpdateKeys: {
    all: ['mod-updates'] as const,
    game: (gameId: string) => ['mod-updates', gameId] as const,
  },
  matchUpdateCandidates: (...args: unknown[]) => mocks.matchUpdateCandidates(...args),
  useModUpdates: () => ({ data: mocks.updates }),
  usePendingGameUpdates: () => ({ data: mocks.pendingQueue }),
  useCancelPendingGameUpdate: () => ({ mutate: mocks.cancelPendingMutate, isPending: false }),
  useCheckModUpdates: () => ({ mutate: mocks.checkMutate, isPending: false }),
  useDismissModUpdate: () => ({ mutate: mocks.dismissMutate, isPending: false }),
  useDownloadModUpdateFile: () => ({ mutate: mocks.downloadMutate, isPending: false }),
}));

const sampleUpdate: ModUpdateCheckDto = {
  mod_id: 'mod-1',
  mod_name: 'Ayaka Skin',
  folder_path: 'C:/Mods/Ayaka',
  is_safe: false,
  gb_item_id: 500,
  local_version: '1.0',
  remote_version: '1.2',
  remote_date_modified: 2000,
  status: 'available',
  confidence: 'file_hash',
  diff: {
    added: [],
    changed: [
      {
        file_id: 99,
        file_name: 'ayaka_v12.zip',
        filesize: 2048,
        download_url: 'https://gamebanana.com/dl/99',
        md5: 'deadbeef',
        date_added: 2000,
        change_kind: 'changed',
      },
    ],
    removed: [],
  },
  last_checked_at: '2026-12-18T16:00:00Z',
  last_error: null,
  modified_locally: false,
  prearmed_next_update: false,
  available_newer_files: [],
};

describe('ModUpdatesSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.updates = [sampleUpdate];
    mocks.pendingQueue = [];
    mocks.matches = [];
    mocks.matchUpdateCandidates.mockImplementation(async () => mocks.matches);
  });

  it('shows file-level diff and triggers download/dismiss actions', () => {
    render(
      <ModUpdatesSection gameId="gimi" folderPath={'C:\\Mods\\Ayaka'} safeModeActive={false} />,
    );

    expect(screen.getByText('ayaka_v12.zip')).toBeInTheDocument();
    expect(screen.getByText('preview:mod_updates.available_badge:1')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'preview:mod_updates.download' }));
    expect(mocks.downloadMutate).toHaveBeenCalledWith(
      { modId: 'mod-1', fileId: 99 },
      expect.any(Object),
    );

    fireEvent.click(screen.getByRole('button', { name: 'preview:mod_updates.dismiss' }));
    expect(mocks.dismissMutate).toHaveBeenCalledWith('mod-1', expect.any(Object));
  });

  it('hides NSFW mod updates when Safe Mode is active', () => {
    const { container } = render(
      <ModUpdatesSection gameId="gimi" folderPath="C:/Mods/Ayaka" safeModeActive={true} />,
    );
    expect(container.firstChild).toBeNull();
  });

  it('handles null pendingQueue data without crashing and renders queued updates', () => {
    mocks.pendingQueue = null;
    render(
      <ModUpdatesSection gameId="gimi" folderPath={'C:\\Mods\\Ayaka'} safeModeActive={false} />,
    );
    expect(screen.getByText('ayaka_v12.zip')).toBeInTheDocument();

    mocks.pendingQueue = [{ queue_id: 'q-1', mod_name: 'Ayaka Skin', file_id: 99 }];
    render(
      <ModUpdatesSection gameId="gimi" folderPath={'C:\\Mods\\Ayaka'} safeModeActive={false} />,
    );
    expect(screen.getByText('preview:mod_updates.pending_waiting_game')).toBeInTheDocument();
  });

  it('shows warning badge when a candidate triggers a safety veto', async () => {
    mocks.matches = [
      {
        file_id: 99,
        file_name: 'ayaka_v12.zip',
        path_jaccard: 0.1,
        name_source_kept: 0.1,
        ini_jaccard: 0,
        folder_token_jaccard: 0,
        composite_score: 0.1,
        candidate_nested_archive: false,
        veto_reason: 'unproven_size_growth',
      },
    ];
    render(
      <ModUpdatesSection gameId="gimi" folderPath={'C:\\Mods\\Ayaka'} safeModeActive={false} />,
    );

    await waitFor(() => {
      expect(screen.getByText('preview:mod_updates.veto_badge')).toBeInTheDocument();
    });
    expect(screen.getByText('preview:mod_updates.veto_badge')).toHaveAttribute(
      'title',
      'preview:mod_updates.veto.unproven_size_growth',
    );
  });

  it('hides Accept local edits when clean and shows it when modified_locally is true', () => {
    const { rerender } = render(
      <ModUpdatesSection gameId="gimi" folderPath="C:/Mods/Ayaka" safeModeActive={false} />,
    );
    expect(screen.queryByText('preview:mod_updates.accept_local_btn')).not.toBeInTheDocument();

    mocks.updates = [{ ...sampleUpdate, modified_locally: true }];
    rerender(<ModUpdatesSection gameId="gimi" folderPath="C:/Mods/Ayaka" safeModeActive={false} />);
    expect(screen.getByText('preview:mod_updates.modified_locally_badge')).toBeInTheDocument();
  });
});
