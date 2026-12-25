import { useEffect, useRef } from 'react';
import { Channel } from '@tauri-apps/api/core';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands, type BrowserDownloadDto, type ImportItem } from '@/shared/api/tauri/bindings';
import type { ObjectSummary } from '@/entities/game-object';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { discoverKeys } from './useDiscoverData';
import {
  useDiscoverInstallStore,
  type TrackedDiscoverInstall,
} from '../model/useDiscoverInstallStore';
import { fetchEnabledModsUnderObject } from '../utils/enabledModsPreview';

function isAutoCommittableItem(item: ImportItem, hasSpecificTarget: boolean): boolean {
  if (item.status === 'skipped' || item.status === 'failed' || item.status === 'cancelled') {
    return false;
  }
  if (item.reviewGate.reasons.length > 0) return false;
  if (hasSpecificTarget) {
    return Boolean(item.destinationObjectId || item.destinationPath);
  }
  return item.identityMatchStatus === 'auto_matched' && Boolean(item.destinationObjectId);
}

export async function enableImportedModExclusively(
  gameId: string,
  importedPath: string,
  modName: string,
  queryClient: ReturnType<typeof useQueryClient>,
): Promise<boolean> {
  if (typeof commands.executeWorkspaceSwitch !== 'function') return false;
  const result = await commands.executeWorkspaceSwitch(
    {
      game_id: gameId,
      target: {
        kind: 'mod_path',
        value: importedPath,
      },
      desired_enabled: true,
      resolution: 'enable_only_this',
      enable_disabled_ancestors: false,
      parent_enable_confirmation: null,
      origin_surface: 'folder_grid',
    },
    Date.now(),
    null,
  );
  if (result?.primary_path) {
    void publishQueryInvalidations(
      queryClient,
      [['objects', 'list', gameId], ['mod-updates', gameId], discoverKeys.knownIds(gameId)],
      'active',
    );
    void publishQueryScopes(queryClient, [
      'workspaceViewModel',
      'folderStructure',
      'objectRows',
      'objectCounts',
      'modInbox',
    ]);
    toast.success(`Enabled "${modName}"`);
    return true;
  }
  return false;
}

/**
 * Watches finished Discover downloads whose user-chosen action is `install` or
 * `install_exclusive`, runs the standard EMMM2 import batch pipeline safely
 * (resulting mod lands DISABLED by default), and handles exclusive-enable
 * confirmation when requested.
 */
export function useDiscoverInstallQueue({
  gameId,
  downloads,
  objects,
  onOpenModInbox,
}: {
  gameId: string | null;
  downloads: BrowserDownloadDto[];
  objects: ObjectSummary[];
  onOpenModInbox: () => void;
}) {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();
  const tracked = useDiscoverInstallStore((s) => s.tracked);
  const updateTracked = useDiscoverInstallStore((s) => s.updateTracked);
  const setExclusivePrompt = useDiscoverInstallStore((s) => s.setExclusivePrompt);
  const inFlightRef = useRef<Set<string>>(new Set());
  const activeGameIdRef = useRef<string | null>(gameId);
  const mountedRef = useRef(true);

  useEffect(() => {
    activeGameIdRef.current = gameId;
  }, [gameId]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!gameId) return;

    const candidates = downloads.filter((dl) => {
      if (dl.status !== 'finished' || !dl.file_path) return false;
      const entry = tracked[dl.id];
      if (!entry || entry.gameId !== gameId) return false;
      if (entry.action === 'download_only') return false;
      return entry.phase === 'queued' && !inFlightRef.current.has(dl.id);
    });

    for (const dl of candidates) {
      const entry = tracked[dl.id];
      if (!entry || !dl.file_path) continue;
      void runAutoInstall(dl.file_path, entry);
    }

    async function runAutoInstall(archivePath: string, entry: TrackedDiscoverInstall) {
      if (inFlightRef.current.has(entry.downloadId)) return;
      if (
        typeof commands.createImportBatch !== 'function' ||
        typeof commands.analyzeImportBatchWithOptions !== 'function' ||
        typeof commands.setImportItemDecision !== 'function' ||
        typeof commands.commitImportBatch !== 'function'
      ) {
        updateTracked(entry.downloadId, { phase: 'needs_review' });
        return;
      }

      inFlightRef.current.add(entry.downloadId);
      updateTracked(entry.downloadId, { phase: 'installing', error: null });

      try {
        const hasSpecificTarget = Boolean(entry.targetObjectId);
        const batch = await commands.createImportBatch({
          gameId: entry.gameId,
          flow: hasSpecificTarget ? 'specific_import' : 'auto_import',
          targetMode: hasSpecificTarget ? 'specific' : 'auto',
          targetObjectId: entry.targetObjectId,
          targetSubpath: null,
          sources: [{ path: archivePath, sourceKind: 'browser_download' }],
        });

        const channel = new Channel() as Parameters<
          typeof commands.analyzeImportBatchWithOptions
        >[1];
        const analyzed = await commands.analyzeImportBatchWithOptions(
          { batchId: batch.id, password: null, unpackNested: null },
          channel,
        );

        const activeItems = analyzed.items.filter(
          (item) => item.status !== 'skipped' && item.status !== 'cancelled',
        );

        const canAutoCommit =
          activeItems.length === 1 && isAutoCommittableItem(activeItems[0], hasSpecificTarget);

        if (!canAutoCommit) {
          updateTracked(entry.downloadId, {
            phase: 'needs_review',
            batchId: analyzed.id,
          });
          if (!mountedRef.current || activeGameIdRef.current !== entry.gameId) return;
          toast.withAction(
            'info',
            t('queue.needs_review_toast', {
              name: entry.modName,
              defaultValue: `"${entry.modName}" is ready for review in Mod Inbox.`,
            }),
            {
              label: t('detail.open_mod_inbox'),
              onClick: onOpenModInbox,
            },
          );
          return;
        }

        const single = activeItems[0];
        const decision = hasSpecificTarget ? 'keep_specific_target' : 'confirm';
        const decided = await commands.setImportItemDecision({
          itemId: single.id,
          decision,
          destinationObjectId: single.destinationObjectId ?? entry.targetObjectId,
          destinationPath: single.destinationPath,
          canonicalEntryKey: single.selectedEntryKey ?? entry.catalogEntryKey ?? null,
          matchedAlias: single.selectedAliasName ?? entry.catalogName ?? null,
        });

        const report = await commands.commitImportBatch({
          batchId: analyzed.id,
          itemIds: [decided.id],
        });

        if (report.failed > 0 || report.collisions > 0 || report.moved === 0) {
          updateTracked(entry.downloadId, {
            phase: 'needs_review',
            batchId: analyzed.id,
          });
          if (!mountedRef.current || activeGameIdRef.current !== entry.gameId) return;
          toast.withAction(
            'warning',
            t('queue.needs_review_toast', {
              name: entry.modName,
              defaultValue: `"${entry.modName}" needs review in Mod Inbox.`,
            }),
            {
              label: t('detail.open_mod_inbox'),
              onClick: onOpenModInbox,
            },
          );
          return;
        }

        const importedPath =
          decided.result || decided.destinationPath || single.destinationPath || null;

        void publishQueryInvalidations(
          queryClient,
          [
            ['objects', 'list', entry.gameId],
            ['mod-updates', entry.gameId],
            discoverKeys.knownIds(entry.gameId),
          ],
          'active',
        );
        void publishQueryScopes(queryClient, [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
          'modInbox',
        ]);

        if (entry.action === 'install_exclusive' && importedPath) {
          if (entry.preConfirmedExclusive) {
            try {
              await enableImportedModExclusively(
                entry.gameId,
                importedPath,
                entry.modName,
                queryClient,
              );
              updateTracked(entry.downloadId, {
                phase: 'installed',
                batchId: analyzed.id,
                importedPath,
              });
              return;
            } catch (err) {
              if (mountedRef.current && activeGameIdRef.current === entry.gameId) {
                toast.error(formatAppError(err));
              }
            }
          } else {
            const resolvedObjectId = decided.destinationObjectId ?? entry.targetObjectId;
            const resolvedObj = objects.find((obj) => obj.id === resolvedObjectId);
            const objectFolder = resolvedObj?.folder_path ?? entry.targetObjectFolderPath;
            const objectName =
              resolvedObj?.name ?? entry.targetObjectName ?? t('detail.auto_detect');
            let enabledModNames: string[] = [];
            if (objectFolder) {
              try {
                const enabled = await fetchEnabledModsUnderObject(
                  entry.gameId,
                  objectFolder,
                  importedPath,
                );
                enabledModNames = enabled.map((m) => m.name);
              } catch {
                enabledModNames = [];
              }
            }
            updateTracked(entry.downloadId, {
              phase: 'awaiting_exclusive',
              batchId: analyzed.id,
              importedPath,
            });
            if (!mountedRef.current || activeGameIdRef.current !== entry.gameId) return;
            setExclusivePrompt({
              downloadId: entry.downloadId,
              gameId: entry.gameId,
              modName: entry.modName,
              importedPath,
              objectName,
              enabledModNames,
            });
            return;
          }
        }

        updateTracked(entry.downloadId, {
          phase: 'installed',
          batchId: analyzed.id,
          importedPath,
        });
        if (!mountedRef.current || activeGameIdRef.current !== entry.gameId) return;
        toast.success(
          t('queue.installed_toast', {
            name: entry.modName,
            defaultValue: `Installed "${entry.modName}".`,
          }),
        );
      } catch (err) {
        const msg = formatAppError(err);
        updateTracked(entry.downloadId, { phase: 'failed', error: msg });
        if (!mountedRef.current || activeGameIdRef.current !== entry.gameId) return;
        toast.error(
          t('queue.install_failed_toast', {
            name: entry.modName,
            error: msg,
            defaultValue: `Failed to install "${entry.modName}": ${msg}`,
          }),
        );
      } finally {
        inFlightRef.current.delete(entry.downloadId);
      }
    }
  }, [
    downloads,
    gameId,
    objects,
    onOpenModInbox,
    queryClient,
    setExclusivePrompt,
    t,
    tracked,
    updateTracked,
  ]);

  return { enableImportedModExclusively };
}
