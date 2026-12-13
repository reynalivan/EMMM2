import { useAppStore } from '@/app/store';
import type { WorkspaceNode } from '@/entities/workspace';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import {
  buildNodePendingKey,
  isWorkspaceGameCurrent,
  isWorkspaceObjectNode,
  nextWorkspaceIntentRevision,
  subscribeWorkspaceRootEpoch,
  type WorkspaceSwitchEffectsOptions,
  type WorkspaceSwitchSurface,
} from './workspaceSwitchOps';

export interface WorkspaceNodeSwitchOptions extends WorkspaceSwitchEffectsOptions {
  /** Skips transient feedback when a newer toggle intent has superseded this result. */
  shouldNotifyResult?: () => boolean;
  intentRevision?: number;
  onSourceEpochResolved?: (epoch: string) => void;
}

export interface WorkspaceNodeSwitchOutcome {
  path: string;
  settled: Promise<void>;
  resumeSync: () => Promise<void>;
  diskRevision: number | null;
  sourceEpoch?: string;
}

export interface LatestNodeToggleIntent {
  desiredEnabled: boolean;
  pendingRevision: number;
  node: WorkspaceNode;
  surface: WorkspaceSwitchSurface;
  options?: WorkspaceSwitchEffectsOptions;
  execute: (
    node: WorkspaceNode,
    desiredEnabled: boolean,
    surface: WorkspaceSwitchSurface,
    options?: WorkspaceNodeSwitchOptions,
  ) => Promise<WorkspaceNodeSwitchOutcome | null>;
  completion: Promise<string | null>;
  resolve: (path: string | null) => void;
  reject: (error: unknown) => void;
}

export interface LatestFolderPathIntent {
  path: string;
  expectedIdentity?: string;
  desiredEnabled: boolean;
  pendingRevision: number;
  completion: Promise<string | null>;
  resolve: (path: string | null) => void;
  reject: (error: unknown) => void;
}

export interface SwitchRecord {
  physicalIdentity?: string;
  desiredEnabled?: boolean;
  revision?: number;
  pending: boolean;
  node?: WorkspaceNode;
  nodeIntent?: LatestNodeToggleIntent;
  pathIntent?: LatestFolderPathIntent;
  aliases: Set<string>;
  diskObservation?: {
    path: string;
    enabled: boolean;
    revision: number;
    sourceEpoch?: string;
  };
  syncError?: unknown;
  sourceEpochHint?: string;
  resumeSync?: () => void;
  syncRefreshPaused?: boolean;
}

export const switchRecords = new Map<string, SwitchRecord>();
const folderAliases = new Map<string, Map<string, string>>();
export const rootsByGame = new Map<string, string>();

export function removeRecordAliases(key: string, record: SwitchRecord): void {
  if (record.aliases.size === 0) return;
  const gameId = key.slice(0, key.indexOf(':folder:'));
  for (const path of record.aliases) {
    const aliasKey = scopedPendingKey(gameId, path);
    const identities = folderAliases.get(aliasKey);
    const identity = record.physicalIdentity ?? '';
    if (identities?.get(identity) === key) identities.delete(identity);
    if (identities?.size === 0) folderAliases.delete(aliasKey);
  }
  record.aliases.clear();
}

export function addRecordAlias(
  gameId: string,
  key: string,
  record: SwitchRecord,
  path: string,
): void {
  const canonical = canonicalPathKey(path) ?? path;
  const aliasKey = scopedPendingKey(gameId, canonical);
  let identities = folderAliases.get(aliasKey);
  if (!identities) {
    identities = new Map();
    folderAliases.set(aliasKey, identities);
  }
  identities.set(record.physicalIdentity ?? '', key);
  record.aliases.add(canonical);
}

export function deleteSwitchRecord(key: string): void {
  const record = switchRecords.get(key);
  if (record) removeRecordAliases(key, record);
  switchRecords.delete(key);
}

export function discardGameSwitchRecords(gameId: string, preserveEpoch?: string): void {
  for (const [key, record] of switchRecords) {
    if (
      key.startsWith(`${gameId}:`) &&
      (preserveEpoch === undefined ||
        (record.diskObservation?.sourceEpoch !== preserveEpoch &&
          record.sourceEpochHint !== preserveEpoch))
    ) {
      deleteSwitchRecord(key);
    }
  }
  publishPendingSnapshot();
}

subscribeWorkspaceRootEpoch((gameId, epoch) => discardGameSwitchRecords(gameId, epoch));

export function switchRecord(key: string): SwitchRecord {
  let record = switchRecords.get(key);
  if (!record) {
    record = { pending: false, aliases: new Set() };
    switchRecords.set(key, record);
  }
  return record;
}

const subscribers = new Set<() => void>();
let pendingSnapshotVersion = 0;

export function publishPendingSnapshot(): void {
  pendingSnapshotVersion += 1;
  subscribers.forEach((subscriber) => subscriber());
}

export function subscribePendingSnapshot(subscriber: () => void): () => void {
  subscribers.add(subscriber);
  return () => subscribers.delete(subscriber);
}

export function getPendingSnapshotVersion(): number {
  return pendingSnapshotVersion;
}

export function scopedPendingKey(gameId: string, key: string): string {
  return `${gameId}:${key}`;
}

export function folderPathPendingKey(
  gameId: string,
  path: string,
  physicalIdentity?: string,
): string {
  if (physicalIdentity) return scopedPendingKey(gameId, `folder:physical:${physicalIdentity}`);
  const canonical = canonicalPathKey(path) ?? path;
  const identities = folderAliases.get(scopedPendingKey(gameId, canonical));
  const indexedKey = identities?.get('') ?? identities?.values().next().value;
  if (indexedKey) return indexedKey;
  const key = scopedPendingKey(gameId, `folder:${canonical}`);
  return switchRecords.has(key) ? `${key}:location:${nextWorkspaceIntentRevision()}` : key;
}

export function nodePendingKey(gameId: string, node: WorkspaceNode): string {
  const ownKey = scopedPendingKey(gameId, buildNodePendingKey(node));
  if (isWorkspaceObjectNode(node)) {
    return ownKey;
  }
  const pathKey = folderPathPendingKey(gameId, node.path, node.filesystem_identity ?? undefined);
  if (!node.id) return pathKey;
  const pathRecord = switchRecords.get(pathKey);
  if (node.id && pathRecord?.node?.id && node.id !== pathRecord.node.id) return ownKey;
  if (
    switchRecords.get(ownKey)?.nodeIntent &&
    (switchRecords.get(ownKey)?.revision ?? 0) >= (switchRecords.get(pathKey)?.revision ?? 0)
  ) {
    return ownKey;
  }
  return pathRecord?.desiredEnabled !== undefined ? pathKey : ownKey;
}

export function markPending(key: string, pending: boolean): void {
  const record = switchRecord(key);
  record.pending = pending;
  if (!pending && record.revision === undefined && !record.nodeIntent && !record.pathIntent) {
    deleteSwitchRecord(key);
  }
  publishPendingSnapshot();
}

export function setPendingDesired(key: string, desiredEnabled: boolean): number {
  const revision = nextWorkspaceIntentRevision();
  Object.assign(switchRecord(key), {
    revision,
    desiredEnabled,
    syncError: undefined,
    resumeSync: undefined,
    syncRefreshPaused: undefined,
  });
  publishPendingSnapshot();
  return revision;
}

export function clearPendingDesired(key: string, expectedRevision: number): void {
  const record = switchRecords.get(key);
  if (record?.revision !== expectedRevision) {
    return;
  }
  record.revision = undefined;
  record.desiredEnabled = undefined;
  record.syncError = undefined;
  record.resumeSync = undefined;
  record.syncRefreshPaused = undefined;
  if (!record.pending && !record.nodeIntent && !record.pathIntent) deleteSwitchRecord(key);
  publishPendingSnapshot();
}

export function retainSwitchRefresh(
  gameId: string,
  key: string,
  record: SwitchRecord,
  intentRevision: number,
  diskRevision: number | null,
  sourceEpoch: string | undefined,
  settled: Promise<void>,
  resume: () => Promise<void>,
): void {
  const isCurrentReceipt = () =>
    isWorkspaceGameCurrent(gameId) &&
    switchRecords.get(key) === record &&
    record.revision === intentRevision &&
    (diskRevision === null ||
      (record.diskObservation?.revision === diskRevision &&
        record.diskObservation.sourceEpoch === sourceEpoch));
  let inFlight: Promise<void> | undefined;
  const observe = (completion: Promise<void>) => {
    inFlight = completion;
    void completion.then(
      () => {
        if (inFlight === completion) inFlight = undefined;
        if (!isCurrentReceipt()) return;
        if (record.syncRefreshPaused) {
          record.resumeSync?.();
          return;
        }
        clearPendingDesired(key, intentRevision);
      },
      (error: unknown) => {
        if (inFlight === completion) inFlight = undefined;
        if (!isCurrentReceipt()) return;
        if (record.syncRefreshPaused) {
          record.resumeSync?.();
          return;
        }
        record.syncError = error;
        publishPendingSnapshot();
      },
    );
  };
  if (diskRevision !== null) {
    record.resumeSync = () => {
      if (
        inFlight ||
        !isCurrentReceipt() ||
        record.pending ||
        record.nodeIntent ||
        record.pathIntent
      )
        return;
      if (useAppStore.getState().gameActivationByGame?.[gameId]?.phase !== 'ready') return;
      record.syncRefreshPaused = false;
      observe(resume());
    };
  }
  observe(settled);
}

export function setObjectBulkPendingDesired(
  gameId: string,
  objectIds: Iterable<string>,
  desiredEnabled: boolean,
  revision: number,
): void {
  let changed = false;
  for (const objectId of objectIds) {
    const key = scopedPendingKey(gameId, `object:${objectId}`);
    Object.assign(switchRecord(key), { revision, desiredEnabled });
    changed = true;
  }
  if (changed) publishPendingSnapshot();
}

export function clearObjectBulkPendingDesired(
  gameId: string,
  objectIds: Iterable<string>,
  revision: number,
): void {
  let changed = false;
  for (const objectId of objectIds) {
    const key = scopedPendingKey(gameId, `object:${objectId}`);
    if (switchRecords.get(key)?.revision !== revision) continue;
    clearPendingDesired(key, revision);
    changed = true;
  }
  if (changed) publishPendingSnapshot();
}

export function setFolderBulkPendingDesired(
  gameId: string,
  paths: Iterable<string>,
  desiredEnabled: boolean,
  revision: number,
  expectedIdentities?: [string, string][],
): void {
  const proofs = new Map(
    expectedIdentities?.map(([path, identity]) => [canonicalPathKey(path) ?? path, identity]),
  );
  let changed = false;
  for (const path of paths) {
    const physicalIdentity = proofs.get(canonicalPathKey(path) ?? path);
    const key = folderPathPendingKey(gameId, path, physicalIdentity);
    const record = switchRecord(key);
    record.physicalIdentity = physicalIdentity ?? record.physicalIdentity;
    Object.assign(record, { revision, desiredEnabled });
    addRecordAlias(gameId, key, record, path);
    changed = true;
  }
  if (changed) publishPendingSnapshot();
}

export function clearFolderBulkPendingDesired(
  gameId: string,
  paths: Iterable<string>,
  revision: number,
): void {
  let changed = false;
  for (const path of paths) {
    const canonical = canonicalPathKey(path) ?? path;
    const identities = folderAliases.get(scopedPendingKey(gameId, canonical));
    if (!identities) continue;
    for (const key of [...identities.values()]) {
      if (switchRecords.get(key)?.revision !== revision) continue;
      clearPendingDesired(key, revision);
      changed = true;
    }
  }
  if (changed) publishPendingSnapshot();
}
