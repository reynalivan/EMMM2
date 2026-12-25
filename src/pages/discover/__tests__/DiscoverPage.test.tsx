import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from '@/shared/ui/toast';
import DiscoverPage from '../DiscoverPage';

vi.unmock('@tanstack/react-query');

const mockSetWorkspaceView = vi.fn();
const mockSetExplorerSearch = vi.fn();
let mockSafeModeEnabled = false;

vi.mock('@/app/store', () => ({
  useAppStore: (
    selector: (s: {
      setWorkspaceView: typeof mockSetWorkspaceView;
      setExplorerSearch: typeof mockSetExplorerSearch;
    }) => unknown,
  ) =>
    selector({
      setWorkspaceView: mockSetWorkspaceView,
      setExplorerSearch: mockSetExplorerSearch,
    }),
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({
    activeGame: { id: 'game-gimi', name: 'Genshin Impact', game_type: 0 },
  }),
}));

vi.mock('@/entities/settings', () => {
  const settingsValue = () => ({
    settings: {
      safety: {
        keywords: [],
        runtime_safe_mode_by_game: { 'game-gimi': mockSafeModeEnabled },
      },
    },
  });
  return {
    useSettings: settingsValue,
    useSettingsValue: settingsValue,
  };
});

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

const mockDiscoverGetCategories = vi.fn();
const mockDiscoverGetSubcategories = vi.fn();
const mockDiscoverGetSearchSuggestions = vi.fn();
const mockDiscoverGetFileContents = vi.fn();
const mockDiscoverGetFeed = vi.fn();
const mockDiscoverGetModDetail = vi.fn();
const mockDiscoverDownloadModFile = vi.fn();
const mockDiscoverListKnownGbIds = vi.fn();
const mockDiscoverListModUpdates = vi.fn();
const mockDiscoverCheckModUpdates = vi.fn();
const mockDiscoverUpdateMod = vi.fn();
const mockDiscoverListModBackups = vi.fn();
const mockDiscoverDeleteModBackup = vi.fn();
const mockDiscoverDeleteAllModBackups = vi.fn();
const mockDiscoverRestoreModBackup = vi.fn();
const mockGetObjectsCmd = vi.fn();
const mockBrowserListDownloads = vi.fn();
const mockBrowserOpenTab = vi.fn();
const mockBrowserPauseDownload = vi.fn();
const mockBrowserResumeDownload = vi.fn();
const mockBrowserCancelDownload = vi.fn();
const mockBrowserDeleteDownload = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    discoverGetCategories: (...args: unknown[]) => mockDiscoverGetCategories(...args),
    discoverGetSubcategories: (...args: unknown[]) => mockDiscoverGetSubcategories(...args),
    discoverGetSearchSuggestions: (...args: unknown[]) => mockDiscoverGetSearchSuggestions(...args),
    discoverGetFileContents: (...args: unknown[]) => mockDiscoverGetFileContents(...args),
    discoverGetFeed: (...args: unknown[]) => mockDiscoverGetFeed(...args),
    discoverGetModDetail: (...args: unknown[]) => mockDiscoverGetModDetail(...args),
    discoverDownloadModFile: (...args: unknown[]) => mockDiscoverDownloadModFile(...args),
    discoverListKnownGbIds: (...args: unknown[]) => mockDiscoverListKnownGbIds(...args),
    discoverListModUpdates: (...args: unknown[]) => mockDiscoverListModUpdates(...args),
    discoverCheckModUpdates: (...args: unknown[]) => mockDiscoverCheckModUpdates(...args),
    discoverUpdateMod: (...args: unknown[]) => mockDiscoverUpdateMod(...args),
    discoverListModBackups: (...args: unknown[]) => mockDiscoverListModBackups(...args),
    discoverDeleteModBackup: (...args: unknown[]) => mockDiscoverDeleteModBackup(...args),
    discoverDeleteAllModBackups: (...args: unknown[]) => mockDiscoverDeleteAllModBackups(...args),
    discoverRestoreModBackup: (...args: unknown[]) => mockDiscoverRestoreModBackup(...args),
    getObjectsCmd: (...args: unknown[]) => mockGetObjectsCmd(...args),
    browserListDownloads: (...args: unknown[]) => mockBrowserListDownloads(...args),
    browserOpenTab: (...args: unknown[]) => mockBrowserOpenTab(...args),
    browserPauseDownload: (...args: unknown[]) => mockBrowserPauseDownload(...args),
    browserResumeDownload: (...args: unknown[]) => mockBrowserResumeDownload(...args),
    browserCancelDownload: (...args: unknown[]) => mockBrowserCancelDownload(...args),
    browserDeleteDownload: (...args: unknown[]) => mockBrowserDeleteDownload(...args),
    browserOpenExternally: vi.fn().mockResolvedValue(undefined),
  },
}));

function renderDiscover() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <DiscoverPage />
    </QueryClientProvider>,
  );
}

describe('DiscoverPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockSafeModeEnabled = false;
    mockDiscoverGetCategories.mockResolvedValue([
      {
        id: 101,
        name: 'Skins',
        mapped_category: 'Character',
        item_count: 25,
        url: null,
        icon_url: null,
        subcategory_count: 0,
        parent_id: null,
      },
      {
        id: 102,
        name: 'UI',
        mapped_category: 'UI',
        item_count: 8,
        url: null,
        icon_url: null,
        subcategory_count: 0,
        parent_id: null,
      },
    ]);
    mockDiscoverGetSubcategories.mockResolvedValue([]);
    mockDiscoverGetSearchSuggestions.mockResolvedValue([]);
    mockDiscoverGetFileContents.mockResolvedValue([]);
    mockDiscoverListModUpdates.mockResolvedValue([]);
    mockDiscoverCheckModUpdates.mockResolvedValue({
      checked: 0,
      updates_found: 0,
      errors: 0,
      skipped_recent: 0,
      items: [],
    });
    mockDiscoverListModBackups.mockResolvedValue([]);
    mockDiscoverDeleteModBackup.mockResolvedValue(true);
    mockDiscoverDeleteAllModBackups.mockResolvedValue(0);
    mockDiscoverRestoreModBackup.mockResolvedValue({
      mod_id: 'mod-1',
      mod_name: 'Ayaka Updateable',
      restored_folder_path: 'E:/Mods/Ayaka',
      restored_version: '1.0',
    });
    mockDiscoverGetFeed.mockResolvedValue({
      items: [
        {
          id: 5001,
          name: 'Ayaka Spring Dress',
          profile_url: 'https://gamebanana.com/mods/5001',
          thumbnail_url: 'https://images.gamebanana.com/img/5001.jpg',
          images: ['https://images.gamebanana.com/img/5001.jpg'],
          author_name: 'ModderA',
          author_avatar: null,
          category_name: 'Skins',
          subcategory_name: null,
          mapped_category: 'Character',
          like_count: 55,
          view_count: 900,
          post_count: 4,
          download_count: null,
          date_added: 1700000000,
          date_modified: 1700000100,
          date_updated: 1700000100,
          is_nsfw: false,
          is_obsolete: false,
          was_featured: true,
          has_files: true,
          version: '1.0',
        },
        {
          id: 5002,
          name: 'NSFW Mod Entry',
          profile_url: 'https://gamebanana.com/mods/5002',
          thumbnail_url: null,
          images: [],
          author_name: 'ModderB',
          author_avatar: null,
          category_name: 'Skins',
          subcategory_name: null,
          mapped_category: 'Character',
          like_count: 10,
          view_count: 200,
          post_count: 1,
          download_count: null,
          date_added: 1700000000,
          date_modified: 1700000100,
          date_updated: 1700000100,
          is_nsfw: true,
          is_obsolete: false,
          was_featured: false,
          has_files: true,
          version: null,
        },
      ],
      total: 2,
      page: 1,
      is_complete: true,
    });
    mockDiscoverListKnownGbIds.mockResolvedValue([]);
    mockGetObjectsCmd.mockResolvedValue({
      objects: [
        {
          id: 'obj-ayaka',
          name: 'Kamisato Ayaka',
          object_type: 'Character',
          thumbnail_path: null,
          mod_count: 3,
          safe_mod_count: 2,
        },
        {
          id: 'obj-hud',
          name: 'Main HUD',
          object_type: 'UI',
          thumbnail_path: null,
          mod_count: 1,
          safe_mod_count: 1,
        },
      ],
    });
    mockBrowserListDownloads.mockResolvedValue([]);
  });

  it('renders categories rail, object filter rail, and mod cards', async () => {
    renderDiscover();

    expect(await screen.findByText('Ayaka Spring Dress')).toBeInTheDocument();
    expect(screen.getAllByText('Skins').length).toBeGreaterThan(0);
    expect(screen.getByText('Kamisato Ayaka')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Options/i })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
  });

  it('filters ObjectList rail by mapped category when selecting a GameBanana category', async () => {
    renderDiscover();

    expect(await screen.findByText('Kamisato Ayaka')).toBeInTheDocument();
    expect(screen.getByText('Main HUD')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /UI/ }));

    expect(screen.getByText('Main HUD')).toBeInTheDocument();
    expect(screen.queryByText('Kamisato Ayaka')).not.toBeInTheDocument();
  });

  it('strictly hides NSFW items when Safe Mode is enabled', async () => {
    mockSafeModeEnabled = true;
    renderDiscover();

    expect(await screen.findByText('Ayaka Spring Dress')).toBeInTheDocument();
    expect(screen.queryByText('NSFW Mod Entry')).not.toBeInTheDocument();
  });

  it('opens detail modal, strips HTML notes, and shows Web Browser fallback on blocked download', async () => {
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Spring Dress',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: 'https://images.gamebanana.com/img/5001.jpg',
      images: ['https://images.gamebanana.com/img/5001.jpg'],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      subcategory_name: null,
      mapped_category: 'Character',
      like_count: 55,
      view_count: 900,
      post_count: 4,
      download_count: null,
      date_added: 1700000000,
      date_modified: 1700000100,
      date_updated: 1700000100,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: true,
      has_files: true,
      version: '1.0',
      description_lines: ['Plain sanitized line'],
      tags: [],
      alternate_sources: [],
      credits: [],
      updates: [],
      files: [
        {
          id: 777,
          file_name: 'ayaka.zip',
          filesize: 1024,
          download_url: 'https://gamebanana.com/dl/777',
          download_count: 10,
          md5: null,
          av_result: 'clean',
          date_added: 1700000000,
          description: null,
          version: null,
          is_archived: false,
        },
      ],
    });
    mockDiscoverDownloadModFile.mockRejectedValue(new Error('download.access_denied'));

    renderDiscover();
    fireEvent.click(await screen.findByText('Ayaka Spring Dress'));

    expect(await screen.findByText('Plain sanitized line')).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Install' }));

    await waitFor(() => {
      expect(
        screen.getByText('Direct download was blocked or requires browser verification'),
      ).toBeInTheDocument();
    });
  });

  it('shows instant Downloaded badge, async html_challenge fallback, and Open in Mod Inbox action', async () => {
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Spring Dress',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: 'https://images.gamebanana.com/img/5001.jpg',
      images: ['https://images.gamebanana.com/img/5001.jpg'],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      subcategory_name: null,
      mapped_category: 'Character',
      like_count: 55,
      view_count: 900,
      post_count: 4,
      download_count: null,
      date_added: 1700000000,
      date_modified: 1700000100,
      date_updated: 1700000100,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: true,
      has_files: true,
      version: '1.0',
      description_lines: ['Plain sanitized line'],
      tags: [],
      alternate_sources: [],
      credits: [],
      updates: [],
      files: [
        {
          id: 777,
          file_name: 'ayaka.zip',
          filesize: 1024,
          download_url: 'https://gamebanana.com/dl/777',
          download_count: 10,
          md5: null,
          av_result: 'clean',
          date_added: 1700000000,
          description: null,
          version: null,
          is_archived: false,
        },
        {
          id: 778,
          file_name: 'ayaka-alt.zip',
          filesize: 2048,
          download_url: 'https://gamebanana.com/dl/778',
          download_count: 5,
          md5: null,
          av_result: 'clean',
          date_added: 1700000000,
          description: null,
          version: null,
          is_archived: false,
        },
      ],
    });
    mockBrowserListDownloads.mockResolvedValue([
      {
        id: 'dl-finished',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'ayaka.zip',
        file_path: 'E:/mods/ayaka.zip',
        source_url: 'https://gamebanana.com/dl/777',
        status: 'finished',
        bytes_total: 1024,
        bytes_received: 1024,
        error_msg: null,
        can_resume: false,
        tab_label: 'Ayaka Spring Dress',
        queue_order: 1,
        started_at: '2026-12-18T10:00:00Z',
        finished_at: '2026-12-18T10:01:00Z',
        gamebanana_item_id: 5001,
        thumbnail_path: null,
        category_name: 'Skins',
      },
      {
        id: 'dl-failed',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'ayaka-alt.zip',
        file_path: null,
        source_url: 'https://gamebanana.com/dl/778',
        status: 'failed',
        bytes_total: null,
        bytes_received: 0,
        error_msg: 'download.html_challenge',
        can_resume: false,
        tab_label: 'Ayaka Spring Dress',
        queue_order: 2,
        started_at: '2026-12-18T10:02:00Z',
        finished_at: null,
        gamebanana_item_id: 5001,
        thumbnail_path: null,
        category_name: 'Skins',
      },
    ]);

    renderDiscover();
    const ayakaCard = await screen.findByText('Ayaka Spring Dress');
    await waitFor(() => {
      expect(screen.getAllByText('Downloaded').length).toBeGreaterThan(1);
    });

    fireEvent.click(ayakaCard);
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(
      await screen.findByText('Direct download was blocked or requires browser verification'),
    ).toBeInTheDocument();
    expect(screen.getByText('download.html_challenge')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Open in Mod Inbox' }));
    expect(mockSetWorkspaceView).toHaveBeenCalledWith('mod-inbox');
  });

  it('shows search autocomplete suggestions and renders rich HTML description', async () => {
    mockDiscoverGetSearchSuggestions.mockResolvedValue(['Ayaka kimono', 'Ayaka spring']);
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Spring Dress',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: null,
      images: [],
      author_name: 'ModderA',
      author_avatar: null,
      author_id: 42,
      author_url: 'https://gamebanana.com/members/42',
      category_name: 'Skins',
      subcategory_name: 'Ayaka',
      mapped_category: 'Character',
      like_count: 55,
      view_count: 900,
      post_count: 0,
      download_count: 100,
      date_added: 1700000000,
      date_modified: 1700000100,
      date_updated: 1700000100,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: true,
      has_files: true,
      version: '1.0',
      description_lines: ['Fallback text'],
      description_html: '<p>Install via <b>GIMI</b> and enable <code>ORFix</code>.</p>',
      tags: ['ORFix'],
      alternate_sources: [],
      requirements: [{ name: 'ORFix', url: 'https://gamebanana.com/tools/1' }],
      license_checklist: { yes: ['Download'], ask: [], no: [] },
      embed_urls: [],
      subscriber_count: 12,
      thanks_count: 4,
      is_withheld: false,
      is_trashed: false,
      credits: [],
      updates: [],
      comments: [],
      files: [],
    });

    renderDiscover();
    const searchBox = await screen.findByRole('combobox', {
      name: 'Search GameBanana... (Ctrl+F)',
    });
    fireEvent.focus(searchBox);
    fireEvent.change(searchBox, { target: { value: 'ay' } });

    expect(await screen.findByText('Ayaka kimono')).toBeInTheDocument();
    fireEvent.mouseDown(screen.getByText('Ayaka kimono'));
    expect((searchBox as HTMLInputElement).value).toBe('Ayaka kimono');

    fireEvent.click(await screen.findByText('Ayaka Spring Dress'));
    expect(await screen.findByText('Requirements & Dependencies')).toBeInTheDocument();
    expect(screen.getByText('ORFix', { selector: 'code' })).toBeInTheDocument();
  });

  it('asks before Update All, updates sequentially, lists failures with Try again, and deletes backups', async () => {
    mockDiscoverListModUpdates.mockResolvedValue([
      {
        mod_id: 'mod-1',
        mod_name: 'Ayaka Updateable',
        folder_path: 'E:/Mods/Ayaka',
        is_safe: true,
        gb_item_id: 5001,
        local_version: '1.0',
        remote_version: '2.0',
        remote_date_modified: 1700001000,
        status: 'available',
        confidence: 'file_hash',
        diff: {
          changed: [
            {
              file_id: 801,
              file_name: 'ayaka_v2.zip',
              filesize: 2048,
              download_url: 'https://gamebanana.com/dl/801',
              md5: null,
              date_added: 1700001000,
              change_kind: 'changed',
            },
          ],
          added: [],
          removed: [],
        },
        last_checked_at: '2026-12-18T10:00:00Z',
        last_error: null,
      },
      {
        mod_id: 'mod-2',
        mod_name: 'Furina Fails Once',
        folder_path: 'E:/Mods/Furina',
        is_safe: true,
        gb_item_id: 5003,
        local_version: '1.0',
        remote_version: '1.5',
        remote_date_modified: 1700002000,
        status: 'available',
        confidence: 'file_hash',
        diff: {
          changed: [
            {
              file_id: 802,
              file_name: 'furina_v15.zip',
              filesize: 4096,
              download_url: 'https://gamebanana.com/dl/802',
              md5: null,
              date_added: 1700002000,
              change_kind: 'changed',
            },
          ],
          added: [],
          removed: [],
        },
        last_checked_at: '2026-12-18T10:00:00Z',
        last_error: null,
      },
    ]);
    mockDiscoverListModBackups.mockResolvedValue([
      {
        backup_id: '20261219T000000_Ayaka_aaaaaaaa',
        mod_id: 'mod-1',
        mod_name: 'Ayaka Updateable',
        original_folder_name: 'Ayaka',
        backup_path: 'E:/Mods/.backup/20261219T000000_Ayaka_aaaaaaaa',
        previous_version: '1.0',
        gb_item_id: 5001,
        size_bytes: 2048,
        created_at: '2026-12-19T00:00:00Z',
      },
    ]);
    mockDiscoverUpdateMod
      .mockResolvedValueOnce({
        mod_id: 'mod-1',
        mod_name: 'Ayaka Updateable',
        backup_path: 'E:/Mods/.backup/b1',
        updated_version: '2.0',
        updated_file_id: 801,
        updated_file_name: 'ayaka_v2.zip',
      })
      .mockRejectedValueOnce(new Error('Network dropped'));

    renderDiscover();
    const updatesBtn = await screen.findByRole('button', { name: /Updates/i });
    fireEvent.click(updatesBtn);

    const updateAllBtn = await screen.findByRole('button', { name: /Update All/i });
    fireEvent.click(updateAllBtn);
    const dialog = await screen.findByRole('alertdialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Update All' }));

    await waitFor(() => {
      expect(mockDiscoverUpdateMod).toHaveBeenCalledTimes(2);
    });
    expect(mockDiscoverUpdateMod).toHaveBeenNthCalledWith(1, 'game-gimi', 'mod-1', null, {
      preserve_info_json: true,
      preserve_custom_preview: true,
      preserve_ini_keybinds: true,
    });
    expect(mockDiscoverUpdateMod).toHaveBeenNthCalledWith(2, 'game-gimi', 'mod-2', null, {
      preserve_info_json: true,
      preserve_custom_preview: true,
      preserve_ini_keybinds: true,
    });

    expect(await screen.findByText('Failed (1)')).toBeInTheDocument();
    expect(screen.getByText('Network dropped')).toBeInTheDocument();

    mockDiscoverUpdateMod.mockResolvedValueOnce({
      mod_id: 'mod-2',
      mod_name: 'Furina Fails Once',
      backup_path: 'E:/Mods/.backup/b2',
      updated_version: '1.5',
      updated_file_id: 802,
      updated_file_name: 'furina_v15.zip',
    });
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => {
      expect(mockDiscoverUpdateMod).toHaveBeenNthCalledWith(3, 'game-gimi', 'mod-2', null, {
        preserve_info_json: true,
        preserve_custom_preview: true,
        preserve_ini_keybinds: true,
      });
    });

    fireEvent.click(screen.getByRole('button', { name: 'Delete All Backups' }));
    fireEvent.click(screen.getAllByRole('button', { name: 'Delete All Backups' })[1]);
    await waitFor(() => {
      expect(mockDiscoverDeleteAllModBackups).toHaveBeenCalledWith('game-gimi');
    });
  });

  it('treats bare numeric queries like 2026 as search text and jumps only on explicit https GameBanana URLs', async () => {
    renderDiscover();
    const searchBox = await screen.findByRole('combobox', {
      name: 'Search GameBanana... (Ctrl+F)',
    });
    fireEvent.change(searchBox, { target: { value: '2026' } });
    fireEvent.submit(searchBox.closest('form')!);

    await waitFor(() => {
      expect(mockDiscoverGetFeed).toHaveBeenCalledWith(expect.objectContaining({ search: '2026' }));
    });
    expect(mockDiscoverGetModDetail).not.toHaveBeenCalledWith(2026);

    mockDiscoverGetModDetail.mockResolvedValueOnce({
      id: 5001,
      name: 'Ayaka URL Jump',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: null,
      images: [],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      mapped_category: 'Character',
      like_count: 1,
      view_count: 1,
      post_count: 0,
      download_count: 1,
      date_added: 1700000000,
      date_modified: 1700000100,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: false,
      has_files: false,
      version: '1.0',
      description_lines: [],
      credits: [],
      updates: [],
      comments: [],
      files: [],
    });
    mockDiscoverGetSearchSuggestions.mockClear();
    fireEvent.change(searchBox, { target: { value: 'https://gamebanana.com/mods/5001' } });
    await waitFor(() => {
      expect(mockDiscoverGetSearchSuggestions).not.toHaveBeenCalled();
    });
    fireEvent.submit(searchBox.closest('form')!);
    expect(await screen.findByText('Ayaka URL Jump')).toBeInTheDocument();
  });

  it('surfaces carryover conflict warning toast across Update All batch results', async () => {
    mockDiscoverListModUpdates.mockResolvedValue([
      {
        mod_id: 'mod-safe',
        mod_name: 'Kei Skin',
        folder_path: 'E:/Mods/Kei',
        is_safe: true,
        gb_item_id: 5001,
        local_version: '1.0',
        remote_version: '2.0',
        remote_date_modified: 1700001000,
        status: 'available',
        confidence: 'file_hash',
        diff: { changed: [], added: [], removed: [] },
        last_checked_at: '2026-12-18T10:00:00Z',
        last_error: null,
      },
    ]);
    mockDiscoverUpdateMod.mockResolvedValueOnce({
      mod_id: 'mod-safe',
      mod_name: 'Kei Skin',
      backup_path: 'E:/Mods/.backup/b1',
      updated_version: '2.0',
      updated_file_id: 801,
      updated_file_name: 'kei_v2.zip',
      carryover: {
        updated_info_json: true,
        copied_custom_preview: false,
        carried_ini_keybinds: 1,
        skipped_ini_conflicts: ['[KeySwap] line index 2 out of range'],
      },
    });

    const warnSpy = vi.spyOn(toast, 'warning');
    renderDiscover();
    fireEvent.click(await screen.findByRole('button', { name: /Updates/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Update All/i }));
    const dialog = await screen.findByRole('alertdialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Update All' }));

    await waitFor(() => {
      expect(warnSpy).toHaveBeenCalledWith(
        expect.stringContaining('1 hotkey conflict(s) were skipped'),
      );
    });
    warnSpy.mockRestore();
  });

  it('supports variant file selection, stopping batch after current mod, and restoring backup', async () => {
    mockDiscoverListModUpdates.mockResolvedValue([
      {
        mod_id: 'mod-multi',
        mod_name: 'Ayaka Variants',
        folder_path: 'E:/Mods/Ayaka',
        is_safe: true,
        gb_item_id: 5001,
        local_version: '1.0',
        remote_version: '2.0',
        remote_date_modified: 1700001000,
        status: 'available',
        confidence: 'file_hash',
        diff: {
          changed: [
            {
              file_id: 801,
              file_name: 'ayaka_std.zip',
              filesize: 1024,
              download_url: 'https://gamebanana.com/dl/801',
              md5: null,
              date_added: 1700001000,
              change_kind: 'changed',
            },
            {
              file_id: 802,
              file_name: 'ayaka_alt.zip',
              filesize: 2048,
              download_url: 'https://gamebanana.com/dl/802',
              md5: null,
              date_added: 1700001001,
              change_kind: 'changed',
            },
          ],
          added: [],
          removed: [],
        },
        last_checked_at: '2026-12-18T10:00:00Z',
        last_error: null,
      },
      {
        mod_id: 'mod-second',
        mod_name: 'Furina Second',
        folder_path: 'E:/Mods/Furina',
        is_safe: true,
        gb_item_id: 5003,
        local_version: '1.0',
        remote_version: '1.2',
        remote_date_modified: 1700002000,
        status: 'available',
        confidence: 'file_hash',
        diff: {
          changed: [
            {
              file_id: 901,
              file_name: 'furina_v12.zip',
              filesize: 1024,
              download_url: 'https://gamebanana.com/dl/901',
              md5: null,
              date_added: 1700002000,
              change_kind: 'changed',
            },
          ],
          added: [],
          removed: [],
        },
        last_checked_at: '2026-12-18T10:00:00Z',
        last_error: null,
      },
    ]);
    mockDiscoverListModBackups.mockResolvedValue([
      {
        backup_id: '20261219T000000_Ayaka_aaaaaaaa',
        mod_id: 'mod-multi',
        mod_name: 'Ayaka Variants',
        original_folder_name: 'Ayaka',
        backup_path: 'E:/Mods/.backup/20261219T000000_Ayaka_aaaaaaaa',
        previous_version: '1.0',
        gb_item_id: 5001,
        size_bytes: 2048,
        created_at: '2026-12-19T00:00:00Z',
      },
    ]);

    let resolveFirst!: (val: unknown) => void;
    mockDiscoverUpdateMod.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveFirst = resolve;
        }),
    );

    renderDiscover();
    fireEvent.click(await screen.findByRole('button', { name: /Updates/i }));

    const fileSelect = await screen.findByRole('combobox', {
      name: 'Select update file for Ayaka Variants',
    });
    fireEvent.change(fileSelect, { target: { value: '802' } });

    fireEvent.click(screen.getByRole('button', { name: /Update All/i }));
    const dialog = await screen.findByRole('alertdialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Update All' }));

    const stopBtn = await screen.findByRole('button', { name: 'Stop' });
    fireEvent.click(stopBtn);

    resolveFirst({
      mod_id: 'mod-multi',
      mod_name: 'Ayaka Variants',
      backup_path: 'E:/Mods/.backup/b1',
      updated_version: '2.0',
      updated_file_id: 802,
      updated_file_name: 'ayaka_alt.zip',
      carryover: null,
    });

    await waitFor(() => {
      expect(mockDiscoverUpdateMod).toHaveBeenCalledTimes(1);
    });
    expect(mockDiscoverUpdateMod).toHaveBeenCalledWith(
      'game-gimi',
      'mod-multi',
      802,
      expect.any(Object),
    );

    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    await waitFor(() => {
      expect(mockDiscoverRestoreModBackup).toHaveBeenCalledWith(
        'game-gimi',
        '20261219T000000_Ayaka_aaaaaaaa',
      );
    });
  });

  it('opens #modId jump, Lightbox image preview zoom, and jumps to Library for downloaded mods', async () => {
    mockDiscoverListKnownGbIds.mockResolvedValue([5001]);
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Spring Dress',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: 'https://images.gamebanana.com/img/5001.jpg',
      images: ['https://images.gamebanana.com/img/5001.jpg'],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      mapped_category: 'Character',
      like_count: 55,
      view_count: 900,
      post_count: 0,
      download_count: 100,
      date_added: 1700000000,
      date_modified: 1700000100,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: true,
      has_files: false,
      version: '1.0',
      description_lines: [],
      credits: [],
      updates: [],
      comments: [],
      files: [],
    });

    renderDiscover();
    const searchBox = await screen.findByRole('combobox', {
      name: 'Search GameBanana... (Ctrl+F)',
    });
    fireEvent.change(searchBox, { target: { value: '#5001' } });
    fireEvent.submit(searchBox.closest('form')!);

    const zoomTrigger = await screen.findByRole('button', { name: 'Open full-size image preview' });
    fireEvent.click(zoomTrigger);
    expect(await screen.findByRole('button', { name: '1:1 Size' })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: '1:1 Size' })).not.toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole('button', { name: 'More actions' }));
    expect(screen.getByRole('menuitem', { name: 'Show in Library' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('menuitem', { name: 'Show in Library' }));
    expect(mockSetExplorerSearch).toHaveBeenCalledWith('Ayaka Spring Dress');
    expect(mockSetWorkspaceView).toHaveBeenCalledWith('mods');
  });

  it('shows TopBar downloads trigger, slide-over drawer, and card queue position', async () => {
    document.body.innerHTML = '<div id="topbar-actions-portal"></div>';
    mockBrowserListDownloads.mockResolvedValue([
      {
        id: 'dl-active-1',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'ayaka_spring.zip',
        file_path: null,
        source_url: 'https://gamebanana.com/dl/1',
        status: 'in_progress',
        bytes_total: 1000,
        bytes_received: 500,
        error_msg: null,
        can_resume: true,
        tab_label: null,
        queue_order: 1,
        started_at: '2026-12-20T10:00:00Z',
        finished_at: null,
        gamebanana_item_id: 5001,
        thumbnail_path: null,
        category_name: 'Skins',
      },
      {
        id: 'dl-queued-2',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'raiden_glow.zip',
        file_path: null,
        source_url: 'https://gamebanana.com/dl/2',
        status: 'requested',
        bytes_total: null,
        bytes_received: 0,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 2,
        started_at: '2026-12-20T10:01:00Z',
        finished_at: null,
        gamebanana_item_id: 5002,
        thumbnail_path: null,
        category_name: 'Skins',
      },
    ]);

    renderDiscover();

    const trigger = await screen.findByRole('button', { name: 'Downloads' });
    await waitFor(() => expect(trigger).toHaveTextContent('2'));
    fireEvent.click(trigger);

    const drawer = await screen.findByRole('dialog', { name: 'Downloads' });
    expect(within(drawer).getByText('ayaka_spring.zip')).toBeInTheDocument();
    expect(within(drawer).getByText('Queued #1')).toBeInTheDocument();

    fireEvent.click(within(drawer).getByRole('button', { name: 'Open Downloads' }));
    expect(mockSetWorkspaceView).toHaveBeenCalledWith('downloads');
  });

  it('opens split side detail panel with visible comments on wide screens and expands to modal', async () => {
    const origMatchMedia = window.matchMedia;
    Object.defineProperty(window, 'matchMedia', {
      writable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        matches: query.includes('1280px'),
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
    });
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Spring Dress',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: 'https://images.gamebanana.com/img/5001.jpg',
      images: ['https://images.gamebanana.com/img/5001.jpg'],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      mapped_category: 'Character',
      like_count: 100,
      view_count: 500,
      post_count: 1,
      date_added: 1700000000,
      date_modified: 1700000100,
      is_nsfw: false,
      was_featured: false,
      has_files: false,
      version: '1.0',
      description_lines: ['Clean outfit'],
      comments: [
        {
          id: 901,
          author_name: 'PlayerOne',
          author_avatar: null,
          labels: [],
          is_pinned: false,
          stamp_score: 2,
          date_added: 1700000200,
          reply_count: 0,
          body_html: '<p>Works great on 5.x!</p>',
        },
      ],
      files: [],
    });

    try {
      renderDiscover();
      const card = await screen.findByRole('button', { name: 'Ayaka Spring Dress' });
      fireEvent.click(card);

      const panel = await screen.findByRole('complementary', { name: 'Ayaka Spring Dress' });
      expect(panel).toBeInTheDocument();
      expect(card).toHaveAttribute('aria-pressed', 'true');
      expect(await within(panel).findByText('Works great on 5.x!')).toBeVisible();

      const resizer = within(panel).getByRole('separator', { name: 'Resize detail panel' });
      expect(resizer).toHaveAttribute('aria-valuenow', '600');
      fireEvent.keyDown(resizer, { key: 'ArrowLeft' });
      expect(resizer).toHaveAttribute('aria-valuenow', '632');

      expect(within(panel).getByRole('button', { name: 'Previous mod' })).toBeDisabled();
      expect(within(panel).getByRole('button', { name: 'Next mod' })).toBeEnabled();

      fireEvent.click(within(panel).getByRole('button', { name: 'Expand view' }));
      expect(await screen.findByRole('dialog')).toBeInTheDocument();
    } finally {
      Object.defineProperty(window, 'matchMedia', { writable: true, value: origMatchMedia });
    }
  });

  it('shows active Options filter chips above grid and clears them on click', async () => {
    renderDiscover();
    expect(await screen.findByText('Ayaka Spring Dress')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Options/i }));
    fireEvent.click(screen.getByLabelText('Hide downloaded'));
    fireEvent.click(screen.getByRole('button', { name: 'Hide' }));

    const hideDownloadedChip = await screen.findByRole('button', { name: 'Hide downloaded' });
    const nsfwHideChip = screen.getByRole('button', { name: 'NSFW Content: Hide' });
    expect(hideDownloadedChip).toBeInTheDocument();
    expect(nsfwHideChip).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reset Filters' })).toBeInTheDocument();

    fireEvent.click(hideDownloadedChip);
    expect(screen.queryByRole('button', { name: 'Hide downloaded' })).not.toBeInTheDocument();

    fireEvent.click(nsfwHideChip);
    expect(screen.queryByRole('button', { name: 'NSFW Content: Hide' })).not.toBeInTheDocument();
  });

  it('exposes direct Sort Order select and omits redundant Popular/Newest tabs', async () => {
    renderDiscover();
    expect(await screen.findByText('Ayaka Spring Dress')).toBeInTheDocument();

    expect(screen.getByRole('combobox', { name: 'Sort Order' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Popular' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Newest' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Featured' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Downloaded' })).toBeInTheDocument();
  });

  it('emits one summary error toast on partial batch clear without per-item error toasts', async () => {
    mockBrowserListDownloads.mockResolvedValue([
      {
        id: 'dl-c1',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'one.zip',
        file_path: 'E:/mods/one.zip',
        source_url: 'https://gamebanana.com/dl/1',
        status: 'finished',
        bytes_total: 100,
        bytes_received: 100,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 1,
        started_at: '2026-12-20T10:00:00Z',
        finished_at: '2026-12-20T10:01:00Z',
        gamebanana_item_id: 5001,
        thumbnail_path: null,
        category_name: 'Skins',
      },
      {
        id: 'dl-c2',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'two.zip',
        file_path: null,
        source_url: 'https://gamebanana.com/dl/2',
        status: 'failed',
        bytes_total: null,
        bytes_received: 0,
        error_msg: 'failed',
        can_resume: false,
        tab_label: null,
        queue_order: 2,
        started_at: '2026-12-20T10:02:00Z',
        finished_at: null,
        gamebanana_item_id: 5002,
        thumbnail_path: null,
        category_name: 'Skins',
      },
    ]);
    mockBrowserDeleteDownload
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('delete failed'));
    const errorSpy = vi.spyOn(toast, 'error').mockImplementation(() => '');

    renderDiscover();
    const trigger = await screen.findByRole('button', { name: 'Downloads' });
    fireEvent.click(trigger);

    const drawer = await screen.findByRole('dialog', { name: 'Downloads' });
    fireEvent.click(within(drawer).getByRole('button', { name: 'Clear' }));

    await waitFor(() => {
      expect(mockBrowserDeleteDownload).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      expect(errorSpy).toHaveBeenCalledTimes(1);
    });
    expect(errorSpy.mock.calls[0]?.[0]).toBe('queue.clear_partial_toast');
    errorSpy.mockRestore();
  });

  it('shows Update Available badge when opening detail without initialSummary', async () => {
    mockBrowserListDownloads.mockResolvedValue([
      {
        id: 'dl-old',
        game_id: 'game-gimi',
        session_id: null,
        filename: 'ayaka_v1.zip',
        file_path: 'E:/mods/ayaka_v1.zip',
        source_url: 'https://gamebanana.com/dl/5001',
        status: 'finished',
        bytes_total: 1000,
        bytes_received: 1000,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 1,
        started_at: '2024-01-01T00:00:00Z',
        finished_at: '2024-01-01T00:01:00Z',
        gamebanana_item_id: 5001,
        thumbnail_path: null,
        category_name: 'Skins',
      },
    ]);
    mockDiscoverGetModDetail.mockResolvedValue({
      id: 5001,
      name: 'Ayaka Updated Without Summary',
      profile_url: 'https://gamebanana.com/mods/5001',
      thumbnail_url: null,
      images: [],
      author_name: 'ModderA',
      author_avatar: null,
      category_name: 'Skins',
      mapped_category: 'Character',
      like_count: 10,
      view_count: 50,
      post_count: 0,
      download_count: 5,
      date_added: 1700000000,
      date_modified: 1767225600,
      date_updated: 1767225600,
      is_nsfw: false,
      is_obsolete: false,
      was_featured: false,
      has_files: false,
      version: '2.0',
      description_lines: [],
      credits: [],
      updates: [],
      comments: [],
      files: [],
    });

    renderDiscover();
    const searchBox = await screen.findByRole('combobox', {
      name: 'Search GameBanana... (Ctrl+F)',
    });
    fireEvent.change(searchBox, { target: { value: '#5001' } });
    fireEvent.submit(searchBox.closest('form')!);

    expect(await screen.findByText('Ayaka Updated Without Summary')).toBeInTheDocument();
    expect(await screen.findByText('Update Available')).toBeInTheDocument();
  });
});
