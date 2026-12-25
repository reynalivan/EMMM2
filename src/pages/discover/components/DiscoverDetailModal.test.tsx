import { describe, expect, it, vi, beforeEach } from 'vitest';
import { toast } from '@/shared/ui/toast';
import { fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import { DiscoverDetailModal } from './DiscoverDetailModal';
import { formatDiscoverError } from '../utils/formatDiscoverError';

const mocks = vi.hoisted(() => ({
  discoverLinkLocalMod: vi.fn().mockResolvedValue({}),
  browserOpenTab: vi.fn().mockResolvedValue('tab-99'),
  adoptOpenedBrowserTab: vi.fn().mockResolvedValue(true),
  downloadMutateAsync: vi.fn().mockResolvedValue(undefined),
  invalidateQueries: vi.fn().mockResolvedValue(undefined),
  fileContents: [] as string[],
  catalogEntries: [] as Array<Record<string, unknown>>,
  detail: {
    id: 77,
    name: 'Spicy NSFW Mod',
    category_name: 'Skins',
    subcategory_name: null as string | null,
    mapped_category: 'Character' as string | null,
    is_nsfw: true,
    is_obsolete: false,
    author_id: 1,
    author_name: 'Author',
    author_avatar: null,
    version: '1.0',
    date_modified: 1000,
    thumbnail_url: null,
    profile_url: 'https://gamebanana.com/mods/77',
    images: [] as string[],
    files: [] as Array<Record<string, unknown>>,
    comments: [] as Array<Record<string, unknown>>,
    text: null,
    like_count: 10,
    download_count: 25,
    view_count: 100,
    post_count: 2,
    subscriber_count: 0,
    thanks_count: 0,
    license: null,
    license_checklist: null as { yes: string[]; ask: string[]; no: string[] } | null,
    credits: [] as Array<{ group_name: string; authors: string[] }>,
    updates: [] as Array<{
      title: string;
      version: string;
      date_added: number;
      changes: string[];
    }>,
    requirements: [] as Array<{ name: string; url: string | null; gb_item_id?: number | null }>,
  },
}));

vi.mock('@tanstack/react-query', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-query')>();
  return {
    ...actual,
    useQueryClient: () => ({ invalidateQueries: mocks.invalidateQueries }),
  };
});

vi.mock('../hooks/useDiscoverData', () => ({
  discoverKeys: {
    knownIds: (gameId: string | null) => ['discover-known-ids', gameId] as const,
  },
  useDiscoverModDetail: () => ({ data: mocks.detail, isLoading: false, error: null }),
  useDiscoverFileContents: () => ({ data: mocks.fileContents, isLoading: false }),
  useDiscoverCanonicalCatalog: () => ({ data: mocks.catalogEntries }),
  useDiscoverDownloadMutation: () => ({
    mutateAsync: mocks.downloadMutateAsync,
    isPending: false,
  }),
  useDiscoverTransferControls: () => ({
    pauseDownload: { isPending: false, mutate: vi.fn() },
    resumeDownload: { isPending: false, mutate: vi.fn() },
    cancelDownload: { isPending: false, mutate: vi.fn() },
  }),
}));

vi.mock('@/entities/browser', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/entities/browser')>()),
  adoptOpenedBrowserTab: (...args: unknown[]) => mocks.adoptOpenedBrowserTab(...args),
}));

const mockGetWorkspaceExplorerPage = vi.fn().mockResolvedValue({
  items: [
    {
      id: 'mod-1',
      name: 'Ayaka Local',
      display_name: 'Ayaka Local',
      folder_name: 'AyakaLocal',
      path: 'Mods/AyakaLocal',
      node_kind: 'terminal_mod',
      is_directory: true,
    },
  ],
  next_cursor: null,
});

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    discoverLinkLocalMod: (...args: unknown[]) => mocks.discoverLinkLocalMod(...args),
    browserOpenTab: (...args: unknown[]) => mocks.browserOpenTab(...args),
    getWorkspaceExplorerPage: (...args: unknown[]) => mockGetWorkspaceExplorerPage(...args),
  },
}));

describe('DiscoverDetailModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.fileContents = [];
    mocks.catalogEntries = [];
  });

  it('blocks NSFW detail body when opened via direct modId under Safe Mode', () => {
    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId('discover-detail-safemode-blocked')).toBeInTheDocument();
  });

  it('invalidates discoverKeys.knownIds when linking a local mod', async () => {
    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'More actions' }));
    fireEvent.click(screen.getByRole('menuitem', { name: /Link Local/i }));
    await screen.findByText('Ayaka Local');
    fireEvent.click(screen.getByRole('button', { name: /^Link$/i }));

    await waitFor(() => expect(mocks.discoverLinkLocalMod).toHaveBeenCalledOnce());
    await waitFor(() =>
      expect(mocks.invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: ['discover-known-ids', 'g1'] }),
      ),
    );
  });

  it('renders Installed and Missing advisory chips for requirements with gb_item_id', () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      requirements: [
        { name: 'Base Framework', url: 'https://gamebanana.com/mods/101', gb_item_id: 101 },
        { name: 'Optional Patch', url: 'https://gamebanana.com/mods/202', gb_item_id: 202 },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        knownGbIds={new Set([101])}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByText('Installed')).toBeInTheDocument();
    expect(screen.getByText('Missing')).toBeInTheDocument();
  });

  it('passes safe filter, drills into container folders, and loads more pages in Link Local picker', async () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
    };
    mockGetWorkspaceExplorerPage
      .mockResolvedValueOnce({
        items: [
          {
            id: null,
            name: 'Ayaka Pack',
            display_name: 'Ayaka Pack',
            folder_name: 'AyakaPack',
            path: 'Mods/Ayaka/AyakaPack',
            node_kind: 'container',
            is_directory: true,
          },
        ],
        next_cursor: 'cursor-1',
      })
      .mockResolvedValueOnce({
        items: [
          {
            id: 'mod-2',
            name: 'Ayaka Page 2',
            display_name: 'Ayaka Page 2',
            folder_name: 'AyakaPage2',
            path: 'Mods/Ayaka/AyakaPage2',
            node_kind: 'terminal_mod',
            is_directory: true,
          },
        ],
        next_cursor: null,
      })
      .mockResolvedValueOnce({
        items: [
          {
            id: 'mod-nested',
            name: 'Ayaka Nested',
            display_name: 'Ayaka Nested',
            folder_name: 'AyakaNested',
            path: 'Mods/Ayaka/AyakaPack/AyakaNested',
            node_kind: 'terminal_mod',
            is_directory: true,
          },
        ],
        next_cursor: null,
      });

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'More actions' }));
    fireEvent.click(screen.getByRole('menuitem', { name: /Link Local/i }));
    await screen.findByText('Ayaka Pack');

    expect(mockGetWorkspaceExplorerPage).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        query: expect.objectContaining({
          safety_filter: 'safe',
          explorer_sub_path: null,
        }),
        cursor: null,
      }),
    );

    fireEvent.click(screen.getByRole('button', { name: 'Load more' }));
    await screen.findByText('Ayaka Page 2');
    expect(mockGetWorkspaceExplorerPage).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ cursor: 'cursor-1' }),
    );

    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    await screen.findByText('Ayaka Nested');
    expect(mockGetWorkspaceExplorerPage).toHaveBeenNthCalledWith(
      3,
      expect.objectContaining({
        query: expect.objectContaining({
          explorer_sub_path: 'AyakaPack',
        }),
      }),
    );
    expect(mocks.discoverLinkLocalMod).not.toHaveBeenCalled();
  });

  it('requires confirmation before downloading an archive with contains_exe', async () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [
        {
          id: 501,
          file_name: 'helper_tool.zip',
          filesize: 2048,
          download_url: 'https://gamebanana.com/dl/501',
          download_count: 10,
          md5: 'abc',
          date_added: 1000,
          contains_exe: true,
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /^Install$/i }));
    expect(mocks.downloadMutateAsync).not.toHaveBeenCalled();

    const confirmBtn = await screen.findByRole('button', { name: /Download Anyway/i });
    fireEvent.click(confirmBtn);

    await waitFor(() => expect(mocks.downloadMutateAsync).toHaveBeenCalledOnce());
  });

  it('adopts opened web browser tab via adoptOpenedBrowserTab', async () => {
    const onClose = vi.fn();
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'More actions' }));
    fireEvent.click(screen.getByRole('menuitem', { name: /Web Browser/i }));

    await waitFor(() =>
      expect(mocks.browserOpenTab).toHaveBeenCalledWith('https://gamebanana.com/mods/77', null),
    );
    await waitFor(() =>
      expect(mocks.adoptOpenedBrowserTab).toHaveBeenCalledWith({
        label: 'tab-99',
        url: 'https://gamebanana.com/mods/77',
        title: 'Spicy NSFW Mod',
        expectedGameId: 'g1',
      }),
    );
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('formats Tauri AppError Browser payloads cleanly when a download fails', async () => {
    const toastSpy = vi.spyOn(toast, 'error').mockImplementation(() => '');
    mocks.downloadMutateAsync.mockRejectedValueOnce({
      type: 'Browser',
      payload: { Download: 'HTTP 403 Forbidden challenge' },
    });
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [
        {
          id: 601,
          file_name: 'ayaka_fix.zip',
          filesize: 2048,
          download_url: 'https://gamebanana.com/dl/601',
          download_count: 10,
          md5: 'abc',
          date_added: 1000,
          contains_exe: false,
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /^Install$/i }));

    await waitFor(() => {
      expect(toastSpy).toHaveBeenCalled();
    });
    const errorToastMsg = String(toastSpy.mock.calls[0]?.[0] ?? '');
    expect(errorToastMsg).toContain('HTTP 403 Forbidden challenge');
    expect(errorToastMsg).not.toContain('[object Object]');
    expect(
      formatDiscoverError(
        { type: 'Browser', payload: { Download: '429 Too Many Requests' } },
        ((key: string) => key) as never,
      ),
    ).toBe('errors.rate_limited');
    expect(
      formatDiscoverError(
        { type: 'Io', payload: 'Failed to parse mod #512: unexpected token' },
        ((key: string) => key) as never,
      ),
    ).toBe('Failed to parse mod #512: unexpected token');
    expect(
      formatDiscoverError(
        { type: 'Io', payload: 'GameBanana server unavailable (HTTP 503). Retry in 20s.' },
        ((key: string) => key) as never,
      ),
    ).toBe('errors.server_down');
    toastSpy.mockRestore();
  });

  it('renders archive contents as a collapsible folder tree with filter for large archives', async () => {
    mocks.fileContents = [
      'AinoMod pochacco/AinoBangA.ib',
      'AinoMod pochacco/AinoBangBlend.buf',
      'AinoMod pochacco/AinoBodyADiffuse.png',
      'AinoMod pochacco/AinoBodyALightMap.dds',
      'AinoMod pochacco/merged.ini',
      'AinoMod pochacco/Textures/f1.dds',
      'AinoMod pochacco/Textures/f2.dds',
      'AinoMod pochacco/Textures/f3.dds',
      'AinoMod pochacco/Textures/f4.dds',
      'AinoMod pochacco/Textures/f5.dds',
      'AinoMod pochacco/Textures/f6.dds',
      'AinoMod pochacco/Textures/f7.dds',
    ];
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [
        {
          id: 701,
          file_name: 'ainomod_pochacco_4e969.zip',
          filesize: 17_720_934,
          download_url: 'https://gamebanana.com/dl/701',
          download_count: 23,
          md5: 'abc',
          date_added: 1000,
          has_contents: true,
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    const toggle = screen.getByRole('button', { name: /Files/i });
    fireEvent.click(toggle);

    expect(await screen.findByText('AinoMod pochacco')).toBeInTheDocument();
    expect(screen.getByText('AinoBangA.ib')).toBeInTheDocument();
    expect(screen.getByText('merged.ini')).toBeInTheDocument();
    expect(screen.queryByText('AinoMod pochacco/AinoBangA.ib')).not.toBeInTheDocument();

    fireEvent.change(screen.getByPlaceholderText('Filter files...'), {
      target: { value: 'merged' },
    });
    expect(screen.getByText('merged.ini')).toBeInTheDocument();
    expect(screen.queryByText('AinoBangA.ib')).not.toBeInTheDocument();
    expect(screen.getByText('1/12')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /AinoMod pochacco/i }));
    expect(screen.queryByText('merged.ini')).not.toBeInTheDocument();
  });

  it('pre-selects recommended object and previews mods disabled by Install & Enable Only This', async () => {
    mockGetWorkspaceExplorerPage.mockResolvedValueOnce({
      items: [
        {
          id: 'mod-old',
          name: 'Aino Classic',
          display_name: 'Aino Classic',
          folder_name: 'AinoClassic',
          path: 'Mods/Aino/AinoClassic',
          node_kind: 'terminal_mod',
          is_directory: true,
          is_enabled: true,
          is_effectively_active: true,
        },
      ],
      next_cursor: null,
    });
    mocks.downloadMutateAsync.mockResolvedValueOnce({ id: 'dl-901' });
    mocks.detail = {
      ...mocks.detail,
      name: 'AinoMod Pochacco',
      subcategory_name: 'Aino',
      category_name: 'Skins',
      mapped_category: 'Character',
      is_nsfw: false,
      files: [
        {
          id: 901,
          file_name: 'ainomod_pochacco.zip',
          filesize: 1024,
          download_url: 'https://gamebanana.com/dl/901',
          download_count: 10,
          md5: 'abc',
          date_added: 1000,
          contains_exe: false,
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[
          {
            id: 'obj-aino',
            name: 'Aino',
            object_type: 'Character',
            folder_path: 'Aino',
            matched_entry_key: null,
            matched_alias_name: null,
            matched_confidence: null,
            matched_reason: null,
            matched_source: null,
            randomizer_mode: null,
            sub_category: null,
            status: 1,
            metadata: '',
            tags: '',
            hash_db: null,
            custom_skins: null,
            is_pinned: false,
            is_auto_sync: false,
            thumbnail_path: null,
            created_at: null,
            mod_count: 1,
            enabled_count: 1,
            safe_mod_count: 1,
            unsafe_mod_count: 0,
            unclassified_mod_count: 0,
            available_update_count: 0,
            is_object_disabled: false,
            has_naming_conflict: false,
            active_mod_paths: null,
          },
        ]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Target Object:/i }));
    const select = screen.getByLabelText('Target Object') as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe('obj-aino'));
    expect(screen.getByRole('option', { name: /Aino · Recommended/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'More install options' }));
    expect(screen.getByRole('menuitem', { name: 'Download Only (Mod Inbox)' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('menuitem', { name: 'Install & Enable Only This' }));

    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('Aino Classic');
    expect(mocks.downloadMutateAsync).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Install & Enable Only This' }));
    await waitFor(() => expect(mocks.downloadMutateAsync).toHaveBeenCalledOnce());
    expect(mocks.downloadMutateAsync).toHaveBeenCalledWith(
      expect.objectContaining({ preferred_object_id: 'obj-aino' }),
    );
  });

  it('hides [trashed] comments and excludes them from the section count', () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [],
      comments: [
        {
          id: 1,
          author_name: 'RemovedUser',
          author_avatar: null,
          labels: [],
          is_pinned: false,
          stamp_score: 0,
          date_added: 1000,
          reply_count: 0,
          body_html: '<p>[trashed]</p>',
        },
        {
          id: 2,
          author_name: 'Alice',
          author_avatar: null,
          labels: [],
          is_pinned: false,
          stamp_score: 3,
          date_added: 1001,
          reply_count: 0,
          body_html: '<p>Love this skin!</p>',
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByText('Comments (1)')).toBeInTheDocument();
    expect(screen.getByText('Love this skin!')).toBeInTheDocument();
    expect(screen.queryByText('[trashed]')).not.toBeInTheDocument();
  });

  it('shows catalog recommendation and match reason chip when object is not yet in library', () => {
    mocks.catalogEntries = [
      {
        entryKey: 'char:furina',
        name: 'Furina',
        category: 'Character',
        metadata: {},
        thumbnailPath: null,
        aliases: ['Focalors'],
      },
    ];
    mocks.detail = {
      ...mocks.detail,
      name: 'Summer Breeze Mod',
      subcategory_name: 'Furina',
      category_name: 'Skins',
      mapped_category: 'Character',
      is_nsfw: false,
      files: [],
      comments: [],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Target Object:/i }));
    expect(screen.getByTestId('target-match-reason')).toHaveTextContent('from category');
    expect(
      screen.getByRole('option', { name: /New: Furina \(Character\) · Recommended/i }),
    ).toBeInTheDocument();
  });

  it('cycles lightbox images with ArrowRight and ArrowLeft keys', () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      images: [
        'https://images.gamebanana.com/img/1.jpg',
        'https://images.gamebanana.com/img/2.jpg',
      ],
      files: [],
      comments: [],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Open full-size image preview' }));
    expect(screen.getByText('1 / 2')).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'ArrowRight' });
    expect(screen.getByText('2 / 2')).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'ArrowLeft' });
    expect(screen.getByText('1 / 2')).toBeInTheDocument();
  });

  it('shows Description with embedded Credits/License and tabs for Comments and Recent Updates', () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [],
      credits: [{ group_name: 'Model', authors: ['CreatorX'] }],
      license_checklist: { yes: ['Download'], ask: [], no: [] },
      updates: [{ title: 'Hotfix', version: '1.1', date_added: 1002, changes: ['Fixed shader'] }],
      comments: [
        {
          id: 10,
          author_name: 'Alice',
          author_avatar: null,
          labels: [],
          is_pinned: false,
          stamp_score: 1,
          date_added: 1001,
          reply_count: 0,
          body_html: '<p>Looks crisp!</p>',
        },
      ],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[]}
        onClose={vi.fn()}
      />,
    );

    const descHeading = screen.getByRole('heading', { name: 'Description' });
    const descSection = descHeading.closest('section')!;
    expect(descSection).toHaveTextContent('Credits');
    expect(descSection).toHaveTextContent('Permissions & License');

    expect(screen.getByRole('tab', { name: 'Comments (1)' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(screen.getByText('Looks crisp!')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Recent Updates (1)' }));
    expect(screen.getByText('Hotfix')).toBeInTheDocument();
    expect(screen.getByText('Fixed shader')).toBeInTheDocument();
    expect(screen.queryByText('Looks crisp!')).not.toBeInTheDocument();
  });

  it('prefers active download over earlier failed row for duplicate file entries', () => {
    mocks.detail = {
      ...mocks.detail,
      is_nsfw: false,
      files: [
        {
          id: 999,
          file_name: 'dup.zip',
          filesize: 1024,
          download_url: 'https://gamebanana.com/dl/999',
          download_count: 10,
          md5: 'abc',
          date_added: 1000,
          contains_exe: false,
        },
      ],
      comments: [],
    };

    render(
      <DiscoverDetailModal
        gameId="g1"
        modId={77}
        objects={[]}
        safeModeActive={false}
        safetyKeywords={[]}
        isDownloaded={false}
        downloads={[
          {
            id: 'dl-failed-old',
            game_id: 'g1',
            session_id: null,
            filename: 'dup.zip',
            file_path: null,
            source_url: 'https://gamebanana.com/dl/999',
            status: 'failed',
            bytes_total: 1024,
            bytes_received: 0,
            error_msg: 'download.html_challenge',
            can_resume: false,
            tab_label: null,
            queue_order: 1,
            started_at: '2026-12-20T09:00:00Z',
            finished_at: null,
            gamebanana_item_id: 77,
            thumbnail_path: null,
            category_name: 'Skins',
          },
          {
            id: 'dl-active-new',
            game_id: 'g1',
            session_id: null,
            filename: 'dup.zip',
            file_path: null,
            source_url: 'https://gamebanana.com/dl/999',
            status: 'in_progress',
            bytes_total: 1024,
            bytes_received: 512,
            error_msg: null,
            can_resume: true,
            tab_label: null,
            queue_order: 2,
            started_at: '2026-12-20T10:00:00Z',
            finished_at: null,
            gamebanana_item_id: 77,
            thumbnail_path: null,
            category_name: 'Skins',
          },
        ]}
        onClose={vi.fn()}
      />,
    );

    expect(
      screen.queryByText('Direct download was blocked or requires browser verification'),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument();
  });
});
