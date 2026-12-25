import { handled, type DemoCommandResult } from './commandResult';
import { getDemoSettings } from './game';
import type {
  ColdStorageArchiveDto,
  ColdStorageCandidateDto,
} from '@/shared/api/tauri/bindings.gen';

let demoColdCandidates: ColdStorageCandidateDto[] = [
  {
    modId: 'demo-cold-cand-1',
    modName: 'Nekomata Neon Streetwear',
    folderPath: 'Zenless/Mods/Nekomata/DISABLED Nekomata Neon Streetwear',
    relativePath: 'Nekomata/DISABLED Nekomata Neon Streetwear',
    isSafe: true,
    sizeBytes: 148_500_000,
    disabledAt: '2026-11-05T10:00:00Z',
    idleDays: 42,
  },
  {
    modId: 'demo-cold-cand-2',
    modName: 'Billy Kid Tactical Jacket',
    folderPath: 'Zenless/Mods/Billy/DISABLED Billy Kid Tactical Jacket',
    relativePath: 'Billy/DISABLED Billy Kid Tactical Jacket',
    isSafe: false,
    sizeBytes: 86_200_000,
    disabledAt: '2026-11-29T10:00:00Z',
    idleDays: 18,
  },
];

let demoColdArchives: ColdStorageArchiveDto[] = [
  {
    modId: 'demo-cold-arch-1',
    gameId: 'demo-zenless',
    modName: 'Ellen Joe Maid Classic',
    originalRelPath: 'Ellen/DISABLED Ellen Joe Maid Classic',
    archiveRelPath: '.emmm-cold/demo-cold-arch-1.emcs',
    isSafe: true,
    originalBytes: 210_000_000,
    compressedBytes: 94_500_000,
    fileCount: 38,
    storageState: 'cold',
    archivedAt: '2026-11-12T08:30:00Z',
  },
];

function buildDemoColdOverview(minIdleDays: number) {
  const candidates = demoColdCandidates.filter((c) => c.idleDays >= minIdleDays);
  const archives = [...demoColdArchives];
  const totalCandidateBytes = candidates.reduce((sum, c) => sum + c.sizeBytes, 0);
  const totalOriginalBytes = archives.reduce((sum, a) => sum + a.originalBytes, 0);
  const totalCompressedBytes = archives.reduce((sum, a) => sum + a.compressedBytes, 0);
  return {
    candidates,
    archives,
    totalCandidateBytes,
    totalOriginalBytes,
    totalCompressedBytes,
    totalReclaimedBytes: Math.max(0, totalOriginalBytes - totalCompressedBytes),
  };
}

function compressDemoColdIds(gameId: string, modIds: string[]) {
  const targetSet = new Set(modIds);
  const toArchive = demoColdCandidates.filter((c) => targetSet.has(c.modId));
  if (toArchive.length === 0) {
    return { processed: 0, failed: 0, reclaimedBytes: 0, errors: [] };
  }
  demoColdCandidates = demoColdCandidates.filter((c) => !targetSet.has(c.modId));
  let reclaimedBytes = 0;
  for (const candidate of toArchive) {
    const compressedBytes = Math.round(candidate.sizeBytes * 0.48);
    reclaimedBytes += candidate.sizeBytes - compressedBytes;
    demoColdArchives = [
      {
        modId: candidate.modId,
        gameId,
        modName: candidate.modName,
        originalRelPath: candidate.relativePath,
        archiveRelPath: `.emmm-cold/${candidate.modId}.emcs`,
        isSafe: candidate.isSafe,
        originalBytes: candidate.sizeBytes,
        compressedBytes,
        fileCount: 24,
        storageState: 'cold',
        archivedAt: new Date().toISOString(),
      },
      ...demoColdArchives,
    ];
  }
  return { processed: toArchive.length, failed: 0, reclaimedBytes, errors: [] };
}

export function resolveDemoColdStorageCommand(
  name: string,
  args: unknown[],
): DemoCommandResult | null {
  switch (name) {
    case 'coldStorageGetOverview': {
      const minIdleDays = Number(args[1] ?? 0) || 0;
      return handled(buildDemoColdOverview(minIdleDays));
    }
    case 'coldStorageCompressMods': {
      const gameId = String(args[0] ?? 'demo-zenless');
      const modIds = Array.isArray(args[1]) ? args[1].map(String) : [];
      // Optional compression preset (args[2]) is ignored for in-memory demo fixtures.
      return handled(compressDemoColdIds(gameId, modIds));
    }
    case 'coldStorageRestoreMod': {
      const modId = String(args[1] ?? '');
      const restored = demoColdArchives.find((a) => a.modId === modId);
      if (!restored) {
        return handled('');
      }
      demoColdArchives = demoColdArchives.filter((a) => a.modId !== modId);
      demoColdCandidates = [
        {
          modId: restored.modId,
          modName: restored.modName,
          folderPath: `Zenless/Mods/${restored.originalRelPath}`,
          relativePath: restored.originalRelPath,
          isSafe: restored.isSafe,
          sizeBytes: restored.originalBytes,
          disabledAt: new Date().toISOString(),
          idleDays: 0,
        },
        ...demoColdCandidates,
      ];
      return handled(restored.originalRelPath);
    }
    case 'coldStorageSweepNow': {
      const gameId = String(args[0] ?? 'demo-zenless');
      const idleDays = getDemoSettings().cold_storage?.idle_days ?? 30;
      const eligibleIds = demoColdCandidates
        .filter((c) => c.idleDays >= idleDays)
        .map((c) => c.modId);
      return handled(compressDemoColdIds(gameId, eligibleIds));
    }
    default:
      return null;
  }
}
