import type {
  AppSettings,
  CreateModInboxBatchInput,
  DeleteProcessedModInboxSourcesInput,
  ImportBatch,
  ImportBatchReport,
  ImportItem,
  ImportSourcePreview,
  ModInboxSnapshot,
  RenameImportItemInput,
  SetImportItemClassificationInput,
  SetImportItemDecisionInput,
} from '@/shared/api/tauri/bindings.gen';
import { getDemoSettings, setDemoSettings } from './game';

const defaultZenlessInbox: ModInboxSnapshot = {
  gameId: 'demo-zenless',
  rootPath: 'C:\\Demo\\Zenless\\ReadyToMove',
  rootState: 'ready',
  readyEntries: [
    {
      entryKey: 'demo-inbox-archive',
      name: 'Nekomata Streetwear.zip',
      path: 'C:\\Demo\\Zenless\\ReadyToMove\\Nekomata Streetwear.zip',
      kind: 'archive',
      archiveFormat: 'zip',
      sizeBytes: 48_234_496,
      modifiedUnixMs: '1789282800000',
      layout: 'wrapper',
      detectedRootCount: 1,
      pendingBatchId: null,
    },
    {
      entryKey: 'demo-inbox-folder',
      name: 'Lumina Square Recolor',
      path: 'C:\\Demo\\Zenless\\ReadyToMove\\Lumina Square Recolor',
      kind: 'folder',
      archiveFormat: null,
      sizeBytes: 12_582_912,
      modifiedUnixMs: '1789279200000',
      layout: 'direct_mod',
      detectedRootCount: 1,
      pendingBatchId: null,
    },
  ],
  processedSources: [],
};

const demoInboxesByGame = new Map<string, ModInboxSnapshot>([
  ['demo-zenless', defaultZenlessInbox],
]);
const demoImportBatches = new Map<string, ImportBatch>();
let demoBatchSequence = 0;

function ensureInboxForGame(gameId: string): ModInboxSnapshot {
  const existing = demoInboxesByGame.get(gameId);
  if (existing) return existing;
  const settings = getDemoSettings();
  const game = settings.games.find((candidate) => candidate.id === gameId);
  const rootPath = game?.ready_to_move_path ?? `C:\\Demo\\${gameId}\\ReadyToMove`;
  const created: ModInboxSnapshot = {
    gameId,
    rootPath,
    rootState: 'ready',
    readyEntries: [],
    processedSources: [],
  };
  demoInboxesByGame.set(gameId, created);
  return created;
}

export function getDemoModInbox(gameId: string): ModInboxSnapshot {
  return ensureInboxForGame(gameId);
}

export function createDemoModInboxFolder(gameId: string): ModInboxSnapshot {
  const current = ensureInboxForGame(gameId);
  const next: ModInboxSnapshot = { ...current, rootState: 'ready' };
  demoInboxesByGame.set(gameId, next);
  return next;
}

export function setDemoModInboxPath(gameId: string, path: string | null): AppSettings {
  const settings = getDemoSettings();
  const trimmed = path?.trim() || null;
  const nextSettings = setDemoSettings({
    ...settings,
    games: settings.games.map((game) =>
      game.id === gameId ? { ...game, ready_to_move_path: trimmed } : game,
    ),
  });
  const current = ensureInboxForGame(gameId);
  demoInboxesByGame.set(gameId, {
    ...current,
    rootPath: trimmed ?? `C:\\Demo\\${gameId}\\ReadyToMove`,
  });
  return nextSettings;
}

export function readCreateModInboxBatchInput(input: unknown): CreateModInboxBatchInput | null {
  if (typeof input !== 'object' || input === null) return null;
  const candidate = input as Record<string, unknown>;
  if (
    typeof candidate.gameId !== 'string' ||
    !Array.isArray(candidate.entryKeys) ||
    !candidate.entryKeys.every((entryKey) => typeof entryKey === 'string')
  ) {
    return null;
  }
  return { gameId: candidate.gameId, entryKeys: candidate.entryKeys };
}

export function readDeleteProcessedInput(
  input: unknown,
): DeleteProcessedModInboxSourcesInput | null {
  if (typeof input !== 'object' || input === null) return null;
  const candidate = input as Record<string, unknown>;
  if (
    typeof candidate.gameId !== 'string' ||
    !Array.isArray(candidate.sourceIds) ||
    !candidate.sourceIds.every((id) => typeof id === 'string')
  ) {
    return null;
  }
  return { gameId: candidate.gameId, sourceIds: candidate.sourceIds };
}

function demoDestination(entryKey: string): {
  objectId: string;
  objectName: string;
  folderName: string;
  targetPath: string;
} {
  return entryKey === 'demo-inbox-archive'
    ? {
        objectId: 'demo-object-nekomata',
        objectName: 'Nekomata',
        folderName: 'Nekomata',
        targetPath: 'Characters/Nekomata/Streetwear',
      }
    : {
        objectId: 'demo-object-lumina',
        objectName: 'Lumina Square',
        folderName: 'Lumina Square',
        targetPath: 'Environment/Lumina Square/Recolor',
      };
}

function createDemoModInboxItem(
  entry: ModInboxSnapshot['readyEntries'][number],
  batchId: string,
): ImportItem {
  const destination = demoDestination(entry.entryKey);
  return {
    id: `${batchId}:demo-import-${entry.entryKey}`,
    batchId,
    sourceKind: entry.kind === 'archive' ? 'archive_root' : 'folder',
    sourcePath: entry.path,
    stagingPath: null,
    plannedName: entry.name.replace(/\.(zip|7z|rar)$/i, ''),
    status: 'ready',
    matchCategory: 'Other',
    subCategory: null,
    classificationMetadata: {},
    sourceMetadata: {},
    categorySuggestions: [],
    canonicalSuggestions: [],
    destinationSuggestions: [
      {
        kind: 'existing_object',
        objectId: destination.objectId,
        canonicalEntryKey: null,
        matchMethod: 'exact_name',
        folderName: destination.folderName,
        targetPath: destination.targetPath,
        confidencePercentage: 94,
        confidenceTier: 'high',
        warning: null,
      },
    ],
    selectedEntryKey: null,
    selectedAliasName: null,
    destinationObjectId: destination.objectId,
    destinationPath: destination.targetPath,
    confidencePercentage: 94,
    confidenceTier: 'high',
    identityMatchStatus: 'auto_matched',
    evidence: [],
    decision: 'reallocate',
    fingerprint: null,
    archiveSha256: null,
    payloadManifest: null,
    duplicateOfItemId: null,
    targetComparison: null,
    analysisRevision: 1,
    analysisAckRevision: 1,
    reviewGate: { reasons: [] },
    diagnostics: [],
    contentKind: 'skin',
    packageShape: 'single',
    result: null,
    error: null,
  };
}

export function createDemoModInboxBatch(input: CreateModInboxBatchInput): ImportBatch {
  const inbox = ensureInboxForGame(input.gameId);
  const entryKeys = new Set(input.entryKeys);
  const selectedEntries = inbox.readyEntries.filter(
    (entry) => entryKeys.has(entry.entryKey) && entry.pendingBatchId === null,
  );
  if (selectedEntries.length === 0 || selectedEntries.length !== entryKeys.size) {
    throw new Error('Select one or more available Mod Inbox entries.');
  }

  demoBatchSequence += 1;
  const id = `demo-mod-inbox-batch-${demoBatchSequence}`;
  const timestamp = new Date().toISOString();
  const batch: ImportBatch = {
    id,
    gameId: input.gameId,
    flow: 'ready_to_move',
    targetMode: 'auto',
    targetObjectId: null,
    targetSubpath: null,
    status: 'awaiting_review',
    sourceArchivePath: null,
    items: selectedEntries.map((entry) => createDemoModInboxItem(entry, id)),
    createdAt: timestamp,
    updatedAt: timestamp,
  };
  demoImportBatches.set(id, batch);
  demoInboxesByGame.set(input.gameId, {
    ...inbox,
    readyEntries: inbox.readyEntries.map((entry) =>
      entryKeys.has(entry.entryKey) ? { ...entry, pendingBatchId: id } : entry,
    ),
  });
  return batch;
}

export function readBatchId(input: unknown): string | null {
  if (typeof input === 'string') return input;
  if (typeof input !== 'object' || input === null) return null;
  const candidate = input as Record<string, unknown>;
  return typeof candidate.batchId === 'string' ? candidate.batchId : null;
}

export function getDemoImportBatch(batchId: string): ImportBatch {
  const batch = demoImportBatches.get(batchId);
  if (!batch) {
    throw new Error('Demo import batch was not found.');
  }
  return batch;
}

export function listDemoImportBatches(gameId: string | null): ImportBatch[] {
  const batches = [...demoImportBatches.values()];
  return gameId ? batches.filter((batch) => batch.gameId === gameId) : batches;
}

export function getDemoLatestResumableImportBatch(gameId: string): ImportBatch | null {
  const active = [...demoImportBatches.values()].filter(
    (batch) => batch.gameId === gameId && batch.status !== 'done' && batch.status !== 'cancelled',
  );
  return active[active.length - 1] ?? null;
}

function updateDemoItem(
  itemId: string,
  updater: (item: ImportItem, batch: ImportBatch) => ImportItem,
): ImportItem {
  for (const [batchId, batch] of demoImportBatches.entries()) {
    const index = batch.items.findIndex((item) => item.id === itemId);
    if (index === -1) continue;
    const nextItem = updater(batch.items[index], batch);
    const nextItems = [...batch.items];
    nextItems[index] = nextItem;
    demoImportBatches.set(batchId, {
      ...batch,
      items: nextItems,
      updatedAt: new Date().toISOString(),
    });
    return nextItem;
  }
  throw new Error(`Demo import item '${itemId}' was not found.`);
}

export function setDemoImportItemClassification(
  input: SetImportItemClassificationInput,
): ImportItem {
  return updateDemoItem(input.itemId, (item) => ({
    ...item,
    matchCategory: input.category,
    subCategory: input.subCategory,
    classificationMetadata: input.metadata,
    status: item.status === 'awaiting_category' ? 'awaiting_destination' : item.status,
  }));
}

export function setDemoImportItemDecision(input: SetImportItemDecisionInput): ImportItem {
  return updateDemoItem(input.itemId, (item) => {
    const suggestion = item.destinationSuggestions.find(
      (candidate) => candidate.objectId === input.destinationObjectId,
    );
    return {
      ...item,
      decision: input.decision,
      destinationObjectId: input.decision === 'skip' ? null : input.destinationObjectId,
      destinationPath:
        input.decision === 'skip'
          ? null
          : (input.destinationPath ?? suggestion?.targetPath ?? item.destinationPath),
      selectedEntryKey: input.canonicalEntryKey ?? item.selectedEntryKey,
      selectedAliasName: input.matchedAlias ?? item.selectedAliasName,
      status: input.decision === 'skip' ? 'skipped' : 'ready',
    };
  });
}

export function renameDemoImportItemPlan(input: RenameImportItemInput): ImportItem {
  return updateDemoItem(input.itemId, (item) => ({
    ...item,
    plannedName: input.plannedName.trim() || item.plannedName,
  }));
}

export function refreshDemoImportItemSuggestions(itemId: string): ImportItem {
  return updateDemoItem(itemId, (item) => item);
}

export function cancelDemoImportBatch(batchId: string): void {
  const batch = getDemoImportBatch(batchId);
  demoImportBatches.set(batchId, {
    ...batch,
    status: 'cancelled',
    items: batch.items.map((item) =>
      item.status === 'done' ? item : { ...item, status: 'cancelled' },
    ),
    updatedAt: new Date().toISOString(),
  });
  const inbox = ensureInboxForGame(batch.gameId);
  demoInboxesByGame.set(batch.gameId, {
    ...inbox,
    readyEntries: inbox.readyEntries.map((entry) =>
      entry.pendingBatchId === batchId ? { ...entry, pendingBatchId: null } : entry,
    ),
  });
}

export function getDemoImportSourcePreview(itemId: string): ImportSourcePreview {
  for (const batch of demoImportBatches.values()) {
    const item = batch.items.find((candidate) => candidate.id === itemId);
    if (!item) continue;
    return {
      itemId: item.id,
      folderCount: 1,
      fileCount: 4,
      totalSizeBytes: 12_582_912,
      entries: [
        { relativePath: 'mod.ini', kind: 'file', depth: 0 },
        { relativePath: 'Textures', kind: 'folder', depth: 0 },
      ],
      thumbnailPath: null,
      imageThumbnails: [],
      truncated: false,
    };
  }
  throw new Error(`Demo import item '${itemId}' was not found.`);
}

export function deleteDemoProcessedModInboxSources(
  input: DeleteProcessedModInboxSourcesInput,
): ModInboxSnapshot {
  const inbox = ensureInboxForGame(input.gameId);
  const targetIds = new Set(input.sourceIds);
  const deletedAt = new Date().toISOString();
  const next: ModInboxSnapshot = {
    ...inbox,
    processedSources: inbox.processedSources.map((source) =>
      targetIds.has(source.sourceId) ? { ...source, sourceDeletedAt: deletedAt } : source,
    ),
  };
  demoInboxesByGame.set(input.gameId, next);
  return next;
}

export function completeDemoModInboxBatch(batchId: string): ImportBatchReport {
  const batch = demoImportBatches.get(batchId);
  if (!batch) {
    throw new Error('The requested demo import batch does not exist.');
  }
  const timestamp = new Date().toISOString();
  const completedItems = batch.items.map((item) =>
    item.decision === 'skip' || item.status === 'skipped'
      ? { ...item, status: 'skipped' as const }
      : {
          ...item,
          status: 'done' as const,
          result: 'Moved to the selected demo destination.',
        },
  );
  const movedItems = completedItems.filter((item) => item.status === 'done');
  const skippedItems = completedItems.filter((item) => item.status === 'skipped');
  const nextBatch: ImportBatch = {
    ...batch,
    status: 'done',
    items: completedItems,
    updatedAt: timestamp,
  };
  demoImportBatches.set(batchId, nextBatch);

  const movedPaths = new Set(movedItems.map((item) => item.sourcePath));
  const skippedPaths = new Set(skippedItems.map((item) => item.sourcePath));
  const inbox = ensureInboxForGame(batch.gameId);
  demoInboxesByGame.set(batch.gameId, {
    ...inbox,
    readyEntries: inbox.readyEntries
      .filter((entry) => !movedPaths.has(entry.path))
      .map((entry) =>
        skippedPaths.has(entry.path) && entry.pendingBatchId === batchId
          ? { ...entry, pendingBatchId: null }
          : entry,
      ),
    processedSources: [
      ...inbox.processedSources,
      ...movedItems.map((item) => {
        const keySuffix = item.id.split(':demo-import-')[1] ?? '';
        const destination = demoDestination(keySuffix);
        return {
          sourceId: item.id,
          name: item.plannedName,
          sourceKind:
            item.sourceKind === 'archive_root' ? ('archive' as const) : ('folder' as const),
          originalPath: item.sourcePath,
          processedPath: `${inbox.rootPath}\\Processed\\${item.plannedName}`,
          processedAt: timestamp,
          sourceDeletedAt: null,
          destinations: [
            {
              objectId: item.destinationObjectId ?? destination.objectId,
              objectName: destination.objectName,
              placedPath: item.destinationPath ?? destination.targetPath,
              plannedName: item.plannedName,
              status: 'done' as const,
            },
          ],
        };
      }),
    ],
  });
  return {
    batchId,
    moved: movedItems.length,
    reallocated: movedItems.length,
    createdCanonicalFolders: 0,
    skipped: skippedItems.length,
    collisions: 0,
    metadataPending: 0,
    failed: 0,
  };
}
