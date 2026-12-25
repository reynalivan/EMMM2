import { handled, type DemoCommandResult } from './commandResult';
import type { BrowserDownloadDto } from '@/shared/api/tauri/bindings.gen';

let demoDownloads: BrowserDownloadDto[] = [
  {
    id: 'demo-download-active',
    game_id: 'demo-zenless',
    session_id: null,
    filename: 'Nekomata Streetwear.zip',
    file_path: null,
    source_url: 'https://example.invalid/nekomata-streetwear.zip',
    status: 'in_progress',
    bytes_total: 48_234_496,
    bytes_received: 31_678_464,
    error_msg: null,
    can_resume: false,
    tab_label: null,
    queue_order: 0,
    started_at: '2026-09-13T06:00:00Z',
    finished_at: null,
    gamebanana_item_id: null,
    thumbnail_path: null,
    category_name: null,
    file_missing: false,
  },
  {
    id: 'demo-download-finished',
    game_id: 'demo-zenless',
    session_id: null,
    filename: 'Lumina Square Recolor.zip',
    file_path: 'C:\\Demo\\Downloads\\Lumina Square Recolor.zip',
    source_url: 'https://example.invalid/lumina-square-recolor.zip',
    status: 'finished',
    bytes_total: 12_582_912,
    bytes_received: 12_582_912,
    error_msg: null,
    can_resume: false,
    tab_label: null,
    queue_order: 1,
    started_at: '2026-09-13T05:30:00Z',
    finished_at: '2026-09-13T05:31:00Z',
    gamebanana_item_id: null,
    thumbnail_path: null,
    category_name: null,
    file_missing: false,
  },
];

let demoBrowserHomepage = 'https://gamebanana.com';
let demoBrowserRetentionDays = 30;

export function resolveDemoBrowserDiscoverCommand(
  name: string,
  args: unknown[],
): DemoCommandResult | null {
  switch (name) {
    case 'browserGetAdblockEnabled':
      return handled(true);
    case 'browserListBookmarks':
    case 'browserListHistory':
    case 'browserGetSessionTabs':
      return handled([]);
    case 'browserGetPrivacySummary':
      return handled({
        bookmarks: 0,
        history_entries: 0,
        saved_permissions: 0,
      });
    case 'browserListDownloads':
      return handled(demoDownloads);
    case 'browserOpenAuthTab':
      return handled('gb-auth-demo');
    case 'browserGetHomepage':
      return handled(demoBrowserHomepage);
    case 'browserGetRetentionDays':
      return handled(demoBrowserRetentionDays);
    case 'browserSaveSessionTabs':
    case 'browserSetAdblockEnabled':
    case 'browserClearHistory':
      return handled(undefined);
    case 'browserCaptureTabPreview':
      return handled(null);
    case 'browserSetHomepage':
      demoBrowserHomepage = String(args[0] ?? demoBrowserHomepage);
      return handled(undefined);
    case 'browserSetRetentionDays':
      demoBrowserRetentionDays = Number(args[0]) || demoBrowserRetentionDays;
      return handled(undefined);
    case 'browserClearOldDownloads': {
      const removable = demoDownloads.filter((download) => download.status === 'finished').length;
      demoDownloads = demoDownloads.filter((download) => download.status !== 'finished');
      return handled(removable);
    }
    case 'browserCancelDownload': {
      const id = String(args[0] ?? '');
      demoDownloads = demoDownloads.map((download) =>
        download.id === id
          ? { ...download, status: 'canceled', finished_at: '2026-09-13T06:15:00Z' }
          : download,
      );
      return handled(undefined);
    }
    case 'browserRetryDownload': {
      const id = String(args[0] ?? '');
      demoDownloads = demoDownloads.map((download) =>
        download.id === id
          ? { ...download, status: 'in_progress', error_msg: null, finished_at: null }
          : download,
      );
      return handled(undefined);
    }
    case 'browserDeleteDownload': {
      const id = String(args[0] ?? '');
      demoDownloads = demoDownloads.filter((download) => download.id !== id);
      return handled(undefined);
    }
    case 'browserGetMaxCacheSizeGb':
      return handled(0);
    case 'browserSetMaxCacheSizeGb':
      return handled(Number(args[0] ?? 0));
    case 'browserPruneDownloadCache':
      return handled({ deleted_count: 0, reclaimed_bytes: 0, total_bytes_remaining: 0 });
    case 'discoverGetCategories':
    case 'discoverGetSubcategories':
    case 'discoverGetSearchSuggestions':
    case 'discoverGetFileContents':
    case 'discoverListKnownGbIds':
    case 'discoverListModUpdates':
    case 'discoverListModBackups':
    case 'discoverGetPostReplies':
    case 'discoverMatchUpdateCandidates':
    case 'discoverListPendingGameUpdates':
    case 'discoverFlushReadyGameUpdates':
    case 'discoverInModToolsCmd':
      return handled([]);
    case 'discoverResolveAuthorId':
    case 'discoverCancelBackfill':
    case 'discoverGetModLink':
      return handled(null);
    case 'discoverBackfillLinkedMods':
      return handled({
        processed: 0,
        total: 0,
        previews_added: 0,
        metadata_updated: 0,
        skipped: 0,
        failed: 0,
        cancelled: false,
      });
    case 'discoverGetFeed':
      return handled({ items: [], total: 0, page: 1, is_complete: true });
    case 'discoverGetModDetail':
      return handled({
        id: Number(args[0] ?? 0),
        name: 'Demo Mod',
        profile_url: 'https://gamebanana.com',
        thumbnail_url: null,
        images: [],
        author_name: 'Demo Creator',
        author_avatar: null,
        author_id: null,
        author_url: null,
        category_name: 'Skins',
        subcategory_name: null,
        mapped_category: 'Character',
        like_count: 0,
        view_count: 0,
        post_count: 0,
        download_count: null,
        date_added: 0,
        date_modified: 0,
        date_updated: 0,
        is_nsfw: false,
        is_obsolete: false,
        was_featured: false,
        has_files: false,
        version: null,
        description_lines: [],
        description_html: null,
        tags: [],
        alternate_sources: [],
        requirements: [],
        license_checklist: null,
        embed_urls: [],
        subscriber_count: null,
        thanks_count: null,
        is_withheld: false,
        is_trashed: false,
        credits: [],
        updates: [],
        comments: [],
        files: [],
      });
    case 'discoverDownloadModFile':
      return handled(demoDownloads[0] ?? null);
    case 'discoverCheckModUpdates':
      return handled({
        checked: 0,
        updates_found: 0,
        errors: 0,
        skipped_recent: 0,
        items: [],
      });
    case 'discoverDismissModUpdate':
    case 'discoverDeleteModBackup':
    case 'discoverUnlinkLocalMod':
      return handled(true);
    case 'discoverDownloadModUpdateFile':
      return handled(demoDownloads[0]);
    case 'discoverUpdateMod':
      return handled({
        mod_id: String(args[1] ?? 'demo-mod'),
        mod_name: 'Demo Mod',
        backup_path: null,
        updated_version: '2.0',
        updated_file_id: 1,
        updated_file_name: 'demo.zip',
        carryover: {
          preserved_info_json: true,
          preserved_custom_preview: true,
          carried_ini_keybinds: 0,
          skipped_ini_conflicts: [],
        },
      });
    case 'discoverDeleteAllModBackups':
      return handled(0);
    case 'discoverRestoreModBackup':
      return handled({
        mod_id: 'demo-mod',
        mod_name: 'Demo Mod',
        restored_folder_path: 'C:/Mods/Demo',
        restored_version: '1.0',
      });
    case 'discoverLinkLocalMod':
      return handled({
        game_id: String(args[0] ?? ''),
        mod_path_key: String(args[2] ?? args[1] ?? ''),
        gb_item_id: 1,
        gb_file_id: null,
        profile_url: String(args[3] ?? 'https://gamebanana.com/mods/1'),
        source: 'manual',
        updated_at: new Date().toISOString(),
      });
    case 'discoverCancelPendingGameUpdate':
    case 'discoverAcceptLocalChanges':
    case 'discoverSetPrearmedIgnore':
      return handled(false);
    default:
      return null;
  }
}
