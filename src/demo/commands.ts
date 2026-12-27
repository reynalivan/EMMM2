import { handled, type DemoCommandResult } from './commandResult';
export type { DemoCommandResult } from './commandResult';
import { resolveDemoBrowserDiscoverCommand } from './browserCommands';
import { resolveDemoColdStorageCommand } from './coldStorageCommands';
import { resolveDemoCollectionCommand } from './collectionCommands';
import {
  cancelDemoImportBatch,
  completeDemoModInboxBatch,
  createDemoModInboxBatch,
  createDemoModInboxFolder,
  deleteDemoProcessedModInboxSources,
  getDemoImportBatch,
  getDemoImportSourcePreview,
  getDemoLatestResumableImportBatch,
  getDemoModInbox,
  listDemoImportBatches,
  readBatchId,
  readCreateModInboxBatchInput,
  readDeleteProcessedInput,
  refreshDemoImportItemSuggestions,
  renameDemoImportItemPlan,
  setDemoImportItemClassification,
  setDemoImportItemDecision,
  setDemoModInboxPath,
} from './modInboxCommands';
import {
  getDemoDupMemberContexts,
  getDemoDupReport,
  getDemoIgnoredPairs,
  hardlinkDemoInternalAsset,
  inspectDemoDupGroup,
  removeDemoIgnoredPair,
  resolveDemoDupBatch,
  scanDemoInternalAssets,
  startDemoDupScan,
} from './dupScanData';
import { readDemoSettings, saveDemoSettings } from './settingsCommands';
import type {
  DupScanEvent,
  ModHealthReport,
  ResolutionRequest,
} from '@/shared/api/tauri/bindings.gen';

import { demoDashboardGateway } from './dashboard';
import { getDemoSettings, setDemoSettings } from './game';
import {
  buildDemoWorkspacePreview,
  buildDemoWorkspaceStructure,
  demoGameSchema,
} from './workspace';

const demoModHealth: ModHealthReport = {
  support_level: 'supported',
  issues: [],
  manifest: {
    referenced: [],
    inactive_only: [],
    orphan: [],
    external_reference: [],
    counts: {
      referenced: 0,
      inactive_only: 0,
      orphan: 0,
      external_reference: 0,
    },
  },
  file_manifest: [],
  controls: [],
};

/**
 * Development-only command data. This is an adapter behind the existing
 * bindings contract, never a replacement component or a browser Tauri shim.
 * Each case must be safe to repeat and must keep all state in memory.
 */
export function resolveDemoCommand(name: string, _args: unknown[]): DemoCommandResult {
  const collectionResult = resolveDemoCollectionCommand(name, _args);
  if (collectionResult) return collectionResult;
  const browserDiscoverResult = resolveDemoBrowserDiscoverCommand(name, _args);
  if (browserDiscoverResult) return browserDiscoverResult;
  const coldStorageResult = resolveDemoColdStorageCommand(name, _args);
  if (coldStorageResult) return coldStorageResult;

  switch (name) {
    case 'getSettings':
      return handled(getDemoSettings());
    case 'saveSettings': {
      const settings = readDemoSettings(_args[0]);
      return settings
        ? handled(saveDemoSettings(settings))
        : handled(Promise.reject(new Error('Demo settings payload is invalid.')));
    }
    case 'setAiApiKey':
      return handled(
        setDemoSettings({
          ...getDemoSettings(),
          ai: { ...getDemoSettings().ai, has_api_key: true },
        }),
      );
    case 'deleteAiApiKey':
      return handled(
        setDemoSettings({
          ...getDemoSettings(),
          ai: { ...getDemoSettings().ai, has_api_key: false },
        }),
      );
    case 'testAiConnection':
      return handled(undefined);
    case 'getDashboardStats':
      return handled(demoDashboardGateway.getDashboardStats(String(_args[0] ?? '') || null));
    case 'getActiveKeybindings':
      return handled(demoDashboardGateway.getActiveKeybindings(String(_args[0] ?? '')));
    case 'getGameSchema':
      return handled(demoGameSchema);
    case 'getWorkspaceStructure':
      return handled(buildDemoWorkspaceStructure(_args[0]));
    case 'getWorkspacePreview':
      return handled(buildDemoWorkspacePreview(_args[0]));
    case 'getObjectsCmd':
      return handled({ objects: buildDemoWorkspaceStructure({}).objects, lost_objects: [] });
    case 'getGames':
      return handled(
        getDemoSettings().games.map((game) => ({
          ...game,
          ready_to_move_path: null,
        })),
      );
    case 'analyzeModHealth':
      return handled(demoModHealth);
    case 'auditGameModDiagnostics':
      return handled({ scanned_ini_count: 0, issues: [] });
    case 'getRuntimeLibraryStatus':
      return handled({
        importer_root: 'demo:/GIMI',
        d3dx_ini_present: false,
        debugger_active: false,
        debugger_toggle_available: false,
        texfx_present: false,
        texfx_includes_enabled: false,
        libraries: [],
        diagnostics: [],
      });
    case 'listFrameDumps':
      return handled([]);
    case 'setRuntimeIncludeEnabled':
    case 'checkManagedLibraryUpdates':
    case 'installManagedRuntimeLibrary':
    case 'resolveShadowingLibrary':
    case 'moveBundledLibraryToBufferValues':
    case 'previewRenameModNamespace':
    case 'applyRenameModNamespace':
    case 'previewSafeIniRepair':
    case 'applySafeIniRepair':
    case 'restoreSafeIniRepair':
    case 'previewMultiIniMerge':
    case 'applyMultiIniMerge':
    case 'inspectFrameDump':
    case 'deleteFrameDumps':
    case 'previewModMerge':
    case 'executeModMerge':
    case 'rollbackModMerge':
    case 'previewAutoVariant':
    case 'applyAutoVariant':
    case 'removeAutoVariant':
    case 'previewQuickIniPatch':
    case 'applyQuickIniPatch':
    case 'restoreQuickIniPatch':
    case 'previewAnimationController':
    case 'applyAnimationController':
    case 'previewMergedAssetRepair':
    case 'executeMergedAssetRepair':
    case 'getIniSyntaxHighlights':
      return handled(
        Promise.reject(new Error('Runtime tooling mutations are unavailable in demo mode.')),
      );
    case 'getModInbox': {
      const settings = getDemoSettings();
      const gameId =
        typeof _args[0] === 'string' && _args[0].length > 0
          ? _args[0]
          : (settings.active_game_id ?? 'demo-zenless');
      return handled(getDemoModInbox(gameId));
    }
    case 'createModInboxFolder': {
      const gameId = typeof _args[0] === 'string' ? _args[0] : '';
      return handled(createDemoModInboxFolder(gameId));
    }
    case 'setModInboxPath': {
      const gameId = typeof _args[0] === 'string' ? _args[0] : '';
      const path = typeof _args[1] === 'string' ? _args[1] : null;
      return handled(setDemoModInboxPath(gameId, path));
    }
    case 'openModInboxFolder':
    case 'revealImportSource':
    case 'revealImportDestination':
    case 'startModInboxWatcher':
    case 'stopModInboxWatcher':
    case 'openInCodeEditor':
    case 'triggerModKeybind':
      return handled(undefined);
    case 'detectExternalCodeEditors':
      return handled([]);
    case 'deleteProcessedModInboxSources': {
      const input = readDeleteProcessedInput(_args[0]);
      return input
        ? handled(deleteDemoProcessedModInboxSources(input))
        : handled(Promise.reject(new Error('Demo delete processed payload is invalid.')));
    }
    case 'createModInboxBatch': {
      const input = readCreateModInboxBatchInput(_args[0]);
      return input
        ? handled(createDemoModInboxBatch(input))
        : handled(Promise.reject(new Error('Demo Mod Inbox payload is invalid.')));
    }
    case 'getImportBatch': {
      const batchId = readBatchId(_args[0]);
      return batchId
        ? handled(getDemoImportBatch(batchId))
        : handled(Promise.reject(new Error('Demo import batch was not found.')));
    }
    case 'getLatestResumableImportBatch': {
      const gameId = typeof _args[0] === 'string' ? _args[0] : '';
      return handled(getDemoLatestResumableImportBatch(gameId));
    }
    case 'markImportBatchReviewStarted':
    case 'retryObjectIdentitySuggestions':
      return handled(undefined);
    case 'previewImportLibraryReadiness': {
      const batchId = typeof _args[0] === 'string' ? _args[0] : '';
      return handled({ batchId, items: [], highCount: 0, mediumCount: 0, reviewStarted: true });
    }
    case 'listImportBatches': {
      const gameId = typeof _args[0] === 'string' ? _args[0] : null;
      return handled(listDemoImportBatches(gameId));
    }
    case 'refreshImportBatchMatches': {
      const batchId = readBatchId(_args[0]);
      return batchId
        ? handled(getDemoImportBatch(batchId))
        : handled(Promise.reject(new Error('Demo import batch was not found.')));
    }
    case 'setImportItemClassification':
      return handled(setDemoImportItemClassification(_args[0] as never));
    case 'setImportItemDecision':
      return handled(setDemoImportItemDecision(_args[0] as never));
    case 'setImportBatchDecisions': {
      const payload = _args[0] as { batchId: string; decisions: unknown[] };
      return handled(
        Promise.resolve().then(() => {
          for (const decision of payload.decisions) {
            setDemoImportItemDecision(decision as never);
          }
          return getDemoImportBatch(payload.batchId);
        }),
      );
    }
    case 'renameImportItemPlan':
      return handled(renameDemoImportItemPlan(_args[0] as never));
    case 'refreshImportItemSuggestions':
      return handled(refreshDemoImportItemSuggestions(String(_args[0] ?? '')));
    case 'getImportSourcePreview':
      return handled(getDemoImportSourcePreview(String(_args[0] ?? '')));
    case 'cancelImportBatch': {
      const batchId = readBatchId(_args[0]);
      if (!batchId) {
        return handled(Promise.reject(new Error('Demo import batch was not found.')));
      }
      cancelDemoImportBatch(batchId);
      return handled(undefined);
    }
    case 'commitImportBatch': {
      const batchId = readBatchId(_args[0]);
      return batchId
        ? handled(completeDemoModInboxBatch(batchId))
        : handled(Promise.reject(new Error('Demo import batch payload is invalid.')));
    }
    case 'getIgnoredPairs':
      return handled(getDemoIgnoredPairs(String(_args[0] ?? '')));
    case 'removeIgnoredPair':
      removeDemoIgnoredPair(String(_args[0] ?? ''));
      return handled(undefined);
    case 'dupScanGetReport':
      return handled(getDemoDupReport(String(_args[0] ?? '')));
    case 'dupScanGetMemberContexts':
      return handled(getDemoDupMemberContexts(String(_args[0] ?? '')));
    case 'dupInspectGroup':
      return handled(inspectDemoDupGroup(String(_args[0] ?? ''), String(_args[1] ?? '')));
    case 'dupScanInternalAssets':
      return handled(scanDemoInternalAssets(String(_args[0] ?? '')));
    case 'dupHardlinkInternalAsset':
      return handled(
        hardlinkDemoInternalAsset(
          String(_args[1] ?? ''),
          Array.isArray(_args[2]) ? (_args[2] as string[]) : [],
        ),
      );
    case 'dupScanStart':
      startDemoDupScan(
        String(_args[0] ?? ''),
        _args[2] as { onmessage?: (event: DupScanEvent) => void } | undefined,
      );
      return handled(undefined);
    case 'dupScanCancel':
      return handled(undefined);
    case 'dupResolveBatch':
      return handled(resolveDemoDupBatch((_args[0] as ResolutionRequest[]) ?? []));
    case 'previewOptimizePlan':
      return handled({
        total_candidates: 0,
        skipped_optimized: 0,
        total_bytes_before: 0,
        sample_paths: [],
      });
    case 'previewOptimizeRun':
      return handled({
        processed: 0,
        optimized: 0,
        skipped: 0,
        failed: 0,
        bytes_before: 0,
        bytes_after: 0,
        cancelled: false,
        failures: [],
      });
    case 'previewOptimizeCancel':
      return handled(null);
    case 'createPreviewMetadataBackup':
      return handled({
        filename: 'preview-meta-1.json.gz',
        game_id: String(_args[0] ?? 'demo'),
        created_at_utc: new Date().toISOString(),
        file_count: 0,
        archive_bytes: 0,
      });
    case 'listPreviewMetadataBackups':
      return handled([]);
    case 'restorePreviewMetadataBackup':
      return handled({ restored_count: 0, skipped_missing: [], skipped_invalid: [] });
    case 'toggleIngameOverlay':
      return handled(false);
    case 'hideIngameOverlay':
      return handled(null);
    case 'saveOverlayBounds':
      return handled(null);
    case 'saveOverlayGamepadConfig':
    case 'getOverlayState':
      return handled({
        revision: 0,
        active_game_id: 'demo-zenless',
        active_game_name: 'Zenless Zone Zero',
        safe_mode_active: false,
        language: 'en',
        theme: 'onyx',
        overlay: { enabled: false, shortcut: 'Alt+W', width: 1120, height: 680, x: null, y: null },
        gamepad: {
          enabled: false,
          toggle_overlay_combo: 'Back+Start',
          filter_active_combo: 'Back+A',
          vibration_enabled: true,
          deadzone: 8000,
        },
      });
    case 'startScreenshotCapture':
      return handled({ active: true, game_id: null, mod_path: null, watch_dir: null });
    case 'importStagedScreenshot':
      return handled('');
    case 'stopScreenshotCapture':
      return handled(null);
    case 'getScreenshotCaptureStatus':
      return handled({ active: false, game_id: null, mod_path: null, watch_dir: null });
    case 'getDefaultXxmiInstallDir':
      return handled({ path: null });
    case 'installPortableXxmiCmd':
      return handled({
        install_root: '',
        launcher_exe: '',
        version: null,
        sha256_verified: false,
      });
    case 'cancelXxmiInstall':
      return handled(null);
    case 'getRunningGameIds':
      return handled([]);
    case 'launchGame':
    case 'launchGameWithMode':
      return handled(undefined);
    case 'launchGameVanilla':
      return handled({
        game_id: typeof _args[0] === 'string' ? _args[0] : 'demo',
        status: 'active_run',
        disabled_mod_count: 0,
        started_at: new Date().toISOString(),
      });
    case 'getVanillaLaunchState':
      return handled(null);
    case 'restoreVanillaLaunchState':
      return handled({
        restored_count: 0,
        skipped_unsafe_count: 0,
        missing_count: 0,
      });
    case 'inspectXxmiRuntimeStatus':
      return handled({
        config_found: false,
        core_libraries_detected: false,
        unsafe_mode: null,
        importer_version: null,
      });
    case 'inspectDirectLoaderConfig':
      return handled({
        d3dx_ini_found: false,
        includes_shared_mods: false,
        suggested_include_line: '',
        has_local_orfix: false,
        has_local_texfx: false,
      });
    case 'patchDirectLoaderIncludeMods':
      return handled(false);
    case 'openDirectLoaderHelpersFolder':
      return handled('');
    case 'setActiveGame': {
      const gameId = typeof _args[0] === 'string' ? _args[0] : null;
      const settings = getDemoSettings();
      if (gameId !== null && !settings.games.some((game) => game.id === gameId)) {
        return handled(Promise.reject(new Error(`Unknown demo game: ${gameId}`)));
      }
      return handled(setDemoSettings({ ...settings, active_game_id: gameId }));
    }
    case 'setTheme': {
      const theme = String(_args[0] ?? 'onyx');
      return handled(setDemoSettings({ ...getDemoSettings(), theme }));
    }
    case 'setLanguage': {
      const language = String(_args[0] ?? 'en');
      return handled(setDemoSettings({ ...getDemoSettings(), language }));
    }
    case 'setDisplayComfort': {
      const display_comfort = _args[0] as ReturnType<typeof getDemoSettings>['display_comfort'];
      return handled(setDemoSettings({ ...getDemoSettings(), display_comfort }));
    }
    case 'cancelGameExecutableDiscovery':
      return handled(undefined);
    case 'importModPreviewFromUrl':
      return handled(String(_args[1] ?? ''));
    case 'getModPreferences':
      return handled({
        variables: [],
        key_cycles: [],
        has_user_ini: false,
        user_ini_path: null,
        disable_binding: null,
        unpersisted_count: 0,
        has_orig_backup: false,
        has_stash: false,
        has_live_mirror: false,
      });
    case 'updateModPreferences':
    case 'resetModUserIniVarsCmd':
    case 'purgeOrphanedUserIniVarsCmd':
    case 'saveModPreferencesToIniCmd':
    case 'restoreModIniOrigBackupsCmd':
      return handled(0);
    case 'enableModIniPersistCmd':
      return handled({
        updated_files: 0,
        updated_vars: 0,
        skipped_files: [],
        frame_reset_skipped: [],
      });
    case 'scanUnpersistedGameModsCmd':
    case 'enableAllModsPersistCmd':
      return handled({
        scanned_mods: 0,
        affected_mods: 0,
        unpersisted_vars: 0,
        updated_files: 0,
        updated_vars: 0,
        skipped_files: [],
        mod_names: [],
      });
    case 'scanActiveModsSaveDiffCmd':
    case 'saveAllActiveModsPreferencesCmd':
      return handled({
        scanned_mods: 0,
        affected_mods: 0,
        changed_vars: 0,
        updated_files: 0,
        updated_vars: 0,
        skipped_files: [],
        diffs: [],
      });
    case 'getSwaplockStatusCmd':
      return handled({
        helper_exists: false,
        toggle_key: 'VK_OEM_5',
        hud_notice: true,
        locked_mods: 0,
        locked_sections: 0,
        scanned_mods: 0,
        can_hud_notice: true,
        sample_mod_names: [],
      });
    case 'applySwaplockCmd':
    case 'unlockSwaplockCmd':
      return handled({
        scanned_mods: 0,
        affected_mods: 0,
        updated_files: 0,
        processed_sections: 0,
        already_locked_sections: 0,
        skipped_non_colliding_sections: 0,
        unlocked_sections: 0,
        helper_written: false,
        helper_removed: false,
        mod_names: [],
      });
    case 'getPendingGameReload':
      return handled(false);
    case 'dismissPendingGameReload':
      return handled(true);
    case 'getLearnedHashStatsCmd':
      return handled({ count: 0 });
    case 'clearLearnedObjectHashesCmd':
      return handled(0);
    case 'takePendingDeepLink':
      return handled(null);
    case 'listDailySnapshotsCmd':
      return handled([]);
    case 'restoreDailySnapshotCmd':
    case 'applyProfileBackupCmd':
      return handled(undefined);
    case 'exportProfileBackupCmd':
    case 'exportDiagnosticBundleCmd':
      return handled(String(_args[0] ?? ''));
    case 'previewProfileBackupCmd':
      return handled({
        format_version: 1,
        created_at_utc: new Date().toISOString(),
        app_version: '2.0.2',
        has_settings: true,
        games_count: 0,
        collections_count: 0,
        gb_links_count: 0,
        unmapped_games: [],
      });
    case 'disableObjectMods':
      return handled({
        success: [],
        failures: [],
        cancelled: false,
        processed_count: 0,
        unprocessed_count: 0,
        collection_impact: { affected_collections: [], modified_count: 0 },
        path_rewrites: [],
        sync_warning: null,
        runtime_sync_generation: null,
        disk_revision: null,
      });
    case 'scanEmptyModFolders':
      return handled([]);
    case 'cleanEmptyModFolders':
      return handled({
        deleted_paths: [],
        failed: [],
        sync_warning: null,
      });
    case 'listIniBackups':
      return handled([]);
    case 'restoreIniBackup':
      return handled({ sync_warning: null });
    case 'diffIniBackup':
      return handled({
        file_name: String(_args[2] ?? 'mod.ini'),
        backup_name: `${String(_args[2] ?? 'mod.ini')}.bak${String(_args[3] ?? 1)}`,
        generation: Number(_args[3] ?? 1),
        live_hash: 'demo-live-hash',
        backup_hash: 'demo-backup-hash',
        truncated: false,
        lines: [],
      });
    case 'restoreKeyviewerBackup':
      return handled(null);
    case 'analyzeModComponentsCmd':
      return handled({ components: [], groups: [] });
    case 'rekeyCycleVarCmd':
      return handled({
        var_name: String(_args[2] ?? '$var'),
        old_key: null,
        new_key: String(_args[3] ?? ''),
        changed_files: [],
        skipped_already_set: true,
      });
    case 'applyKeybindScopeCmd':
      return handled({
        changed_files: [],
        added_object_detected_const: 0,
        injected_override_markers: 0,
        injected_present_resets: 0,
        scoped_key_sections: 0,
        backup_created: false,
      });
    case 'openRecycleBin':
      return handled(null);
    case 'captureDailySnapshotNowCmd':
      return handled({
        filename: 'emmm-snapshot-demo.json.gz',
        created_at_utc: new Date().toISOString(),
        size_bytes: 0,
        game_count: 1,
        collection_count: 0,
      });
    case 'listActionHistory':
      return handled({ items: [], total: 0, has_more: false });
    case 'getActionHistoryDetail':
      return handled({
        entry: {
          id: String(_args[0] ?? 'demo-history'),
          game_id: 'demo-game',
          category: 'toggle',
          action_kind: 'toggle-mod',
          summary_text: 'Demo history entry',
          summary_params_json: '{}',
          status: 'info_only',
          can_undo: false,
          item_count: 0,
          checkpoint_id: null,
          undo_parent_id: null,
          delegated_rollback_ref: null,
          contains_unsafe: false,
          created_at: new Date().toISOString(),
          undone_at: null,
        },
        steps: [],
      });
    case 'previewUndoHistoryAction':
      return handled({
        history_id: String(_args[0] ?? 'demo-history'),
        action_kind: 'toggle-mod',
        summary_text: 'Demo undo preview',
        can_undo: false,
        blockers: ['Demo mode'],
        warnings: [],
        delegated_command: null,
        has_recycle_bin_missing: false,
        safe_mode_blocked_count: 0,
        planned_steps: [],
      });
    case 'undoHistoryAction':
      return handled({
        history_id: String(_args[0] ?? 'demo-history'),
        inverse_history_id: null,
        reverted_count: 0,
        skipped_count: 0,
        warnings: [],
        sync_warning: null,
      });
    case 'previewRedoHistoryAction':
      return handled({
        history_id: String(_args[0] ?? 'demo-history'),
        action_kind: 'toggle-mod',
        summary_text: 'Demo redo preview',
        can_undo: false,
        blockers: ['Demo mode'],
        warnings: [],
        delegated_command: null,
        has_recycle_bin_missing: false,
        safe_mode_blocked_count: 0,
        planned_steps: [],
      });
    case 'redoHistoryAction':
      return handled({
        history_id: String(_args[0] ?? 'demo-history'),
        inverse_history_id: null,
        reverted_count: 0,
        skipped_count: 0,
        warnings: [],
        sync_warning: null,
      });
    case 'listActionCheckpoints':
      return handled([]);
    case 'createManualCheckpoint':
      return handled({
        id: 'demo-checkpoint',
        game_id: String(_args[0] ?? 'demo-game'),
        trigger_kind: 'manual',
        label: String(_args[1] ?? 'Demo Checkpoint'),
        is_pinned: true,
        size_bytes: 0,
        mod_count: 0,
        object_count: 0,
        collection_count: 0,
        created_at: new Date().toISOString(),
      });
    case 'previewCheckpointRestore':
      return handled({
        checkpoint_id: String(_args[0] ?? 'demo-checkpoint'),
        label: 'Demo Checkpoint',
        mods_to_enable: 0,
        mods_to_disable: 0,
        missing_mods: [],
        cold_storage_skipped: [],
        locked_collections_skipped: [],
        objects_to_revert: 0,
        collections_to_restore: 0,
        safe_mode_excluded: 0,
        warnings: [],
      });
    case 'restoreActionCheckpoint':
      return handled({
        checkpoint_id: String(_args[0] ?? 'demo-checkpoint'),
        history_id: 'demo-history',
        toggled_count: 0,
        reverted_objects: 0,
        restored_collections: 0,
        warnings: [],
      });
    case 'deleteActionCheckpoint':
      return handled(null);
    case 'setActionCheckpointPinned':
      return handled(Boolean(_args[1]));
    case 'listCollectionRevisions':
      return handled([]);
    case 'restoreCollectionRevision':
      return handled({
        id: String(_args[0] ?? 'demo-collection'),
        name: 'Demo Collection',
        is_safe: true,
        is_active: false,
        is_locked: false,
        is_unsaved: false,
        sync_ini_preferences: false,
        mod_count: 0,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      });
    case 'runCustomExternalTool':
      return handled({
        tool_id: String(_args[1] ?? ''),
        tool_name: 'Demo Tool',
        launched_elevated: false,
        auto_reconcile_after_exit: false,
      });
    case 'reloadGameConfigConfirmed':
      return handled({ status: 'sent_unconfirmed', binding: 'F10' });
    case 'getObject': {
      const id = String(_args[0] ?? '');
      const obj = buildDemoWorkspaceStructure({}).objects.find((item) => item.id === id) ?? null;
      return handled(obj);
    }
    case 'setModTargetSkin': {
      const nextSkin = typeof _args[2] === 'string' && _args[2].trim() ? _args[2].trim() : null;
      return handled(nextSkin);
    }
    case 'captureModUserIniStashCmd':
      return handled(null);
    case 'restoreModUserIniStashCmd':
      return handled(0);
    case 'syncModLiveStateHelperCmd':
      return handled([]);
    case 'getPreviewVariantPath':
      return handled('');
    case 'clearTranslationCacheCmd':
      return handled(0);
    case 'classifyBundleFrameworks':
      return handled([]);
    case 'resolveMod3dManifestCmd':
      return handled({
        profile_id: 'generic_unlit',
        fingerprint: 'demo',
        draws: [],
        textures: [],
        toggles: [],
        has_emission_map: false,
        warnings: [],
      });
    case 'readMod3dBufferBase64Cmd':
    case 'saveMod3dSnapshotCmd':
      return handled('');
    case 'getMod3dSnapshotPathCmd':
      return handled(null);
    case 'getModFolderSizeBytes':
      return handled(0);
    case 'setModNsfwOverrideCmd':
      return handled(_args[2] !== 'nsfw');
    case 'diffCollectionPresetsCmd':
      return handled({ added_mods: [], removed_mods: [], state_changes: [], ini_var_changes: [] });
    case 'setInModToolBlacklistedCmd':
      return handled([]);
    case 'overlayPressModHotkey':
      return handled(null);
    case 'readModReadmeSnippet':
      return handled(null);
    case 'getOverlayKeybinds':
      return handled({ safe_mode_active: false, objects: [] });
    case 'getModQuickMetaCmd':
      return handled({ personal_note: null, nsfw_override: null, is_safe: true });
    case 'resolveOneClickLinkCmd':
      return handled({ route: 'install_new' });
    case 'saveCustomTools':
      return handled(getDemoSettings());
    case 'previewModpackExport':
      return handled({
        mod_count: 1,
        total_bytes: 1024,
        skipped_missing: 0,
        skipped_unsafe: 0,
        destination_path: 'C:\\Exports\\DemoModpack.zip',
      });
    case 'executeModpackExport':
      return handled({
        output_path: 'C:\\Exports\\DemoModpack.zip',
        exported_count: 1,
        skipped_count: 0,
        total_bytes: 1024,
        manifest_path: null,
        share_code: 'EMMM1:eyJ2IjoxLCJnIjoiZGVtby16ZW5sZXNzIiwiaWRzIjpbMTAxXX0',
      });
    case 'cancelModpackExport':
      return handled(undefined);
    case 'decodeModpackShareCode':
      return handled({ v: 1, g: 'demo-zenless', ids: [101] });
    default:
      // Fail closed: an unmodelled command must never fall through to Tauri
      // while browser QA is running against fixture data.
      return handled(Promise.reject(new Error(`Demo data has no handler for ${name}.`)));
  }
}
