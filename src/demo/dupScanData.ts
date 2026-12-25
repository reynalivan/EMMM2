import type {
  DupGroupInspection,
  DupInternalAssetGroup,
  DupMemberContext,
  DupScanEvent,
  DupScanReport,
  ResolutionRequest,
  ResolutionSummary,
  WhitelistEntry,
} from '@/shared/api/tauri/bindings.gen';
import { isDisabledName } from '@/shared/lib/disabledPrefix';
import { canonicalPathKey } from '@/shared/lib/pathKey';
const demoDupScanReport: DupScanReport = {
  scanId: 'demo-duplicate-scan',
  gameId: 'demo-zenless',
  rootPath: 'C:\\Demo\\Zenless\\Mods',
  totalGroups: 4,
  totalMembers: 9,
  groups: [
    {
      groupId: 'demo-duplicate-group',
      confidenceScore: 94,
      matchReason: 'Matching file hashes',
      isUnsafe: false,
      signals: [{ key: 'hash', detail: '18 matching files', score: 94 }],
      members: [
        {
          modId: 'demo-mod-1',
          version: 1,
          folderPath: 'Characters\\Nekomata\\Streetwear',
          displayName: 'Nekomata Streetwear',
          totalSizeBytes: 367_001_600,
          fileCount: 18,
          isSafe: true,
          confidenceScore: 94,
          signals: [{ key: 'hash', detail: '18 matching files', score: 94 }],
        },
        {
          modId: 'demo-mod-2',
          version: 1,
          folderPath: 'Archive\\Nekomata Streetwear Copy',
          displayName: 'Nekomata Streetwear Copy',
          totalSizeBytes: 367_001_600,
          fileCount: 18,
          isSafe: true,
          confidenceScore: 94,
          signals: [{ key: 'hash', detail: '18 matching files', score: 94 }],
        },
      ],
    },
    {
      groupId: 'demo-duplicate-lumina',
      confidenceScore: 100,
      matchReason: 'Identical BLAKE3 file set',
      isUnsafe: false,
      signals: [{ key: 'blake3', detail: '24 identical files', score: 100 }],
      members: [
        {
          modId: 'demo-mod-lumina-recolor',
          version: 1,
          folderPath: 'Environment\\Lumina Square\\Recolor',
          displayName: 'Lumina Square Recolor',
          totalSizeBytes: 184_549_376,
          fileCount: 24,
          isSafe: true,
          confidenceScore: 100,
          signals: [{ key: 'blake3', detail: '24 identical files', score: 100 }],
        },
        {
          modId: null,
          version: 1,
          folderPath: 'Downloads\\Lumina Square Recolor',
          displayName: 'Lumina Square Recolor (download)',
          totalSizeBytes: 184_549_376,
          fileCount: 24,
          isSafe: true,
          confidenceScore: 100,
          signals: [{ key: 'blake3', detail: '24 identical files', score: 100 }],
        },
      ],
    },
    {
      groupId: 'demo-duplicate-hud',
      confidenceScore: 78,
      matchReason: 'Matching file names and texture dimensions',
      isUnsafe: false,
      signals: [
        { key: 'filename', detail: '8 matching files', score: 80 },
        { key: 'dimensions', detail: '6 matching textures', score: 76 },
      ],
      members: [
        {
          modId: 'demo-mod-minimal-hud',
          version: 1,
          folderPath: 'UI\\Interface\\Minimal HUD',
          displayName: 'Minimal HUD',
          totalSizeBytes: 38_797_312,
          fileCount: 8,
          isSafe: true,
          confidenceScore: 78,
          signals: [{ key: 'filename', detail: '8 matching files', score: 80 }],
        },
        {
          modId: null,
          version: 1,
          folderPath: 'UI\\Interface\\Compact HUD',
          displayName: 'Compact HUD',
          totalSizeBytes: 36_700_160,
          fileCount: 8,
          isSafe: true,
          confidenceScore: 78,
          signals: [{ key: 'dimensions', detail: '6 matching textures', score: 76 }],
        },
      ],
    },
    {
      groupId: 'demo-duplicate-private',
      confidenceScore: 62,
      matchReason: 'Similar metadata and file layout',
      isUnsafe: true,
      signals: [{ key: 'layout', detail: '12 matching paths', score: 62 }],
      members: [
        {
          modId: 'demo-mod-private-variant',
          version: 1,
          folderPath: 'Characters\\Nekomata\\Private Variant',
          displayName: 'Private Variant',
          totalSizeBytes: 96_468_992,
          fileCount: 12,
          isSafe: false,
          confidenceScore: 62,
          signals: [{ key: 'layout', detail: '12 matching paths', score: 62 }],
        },
        {
          modId: 'demo-mod-private-alternate',
          version: 1,
          folderPath: 'Characters\\Nekomata\\Private Alternate',
          displayName: 'Private Alternate',
          totalSizeBytes: 71_303_168,
          fileCount: 12,
          isSafe: false,
          confidenceScore: 62,
          signals: [{ key: 'layout', detail: '12 matching paths', score: 62 }],
        },
        {
          modId: null,
          version: 1,
          folderPath: 'Archive\\Nekomata Private Variant',
          displayName: 'Private Variant (archive)',
          totalSizeBytes: 96_468_992,
          fileCount: 12,
          isSafe: false,
          confidenceScore: 62,
          signals: [{ key: 'layout', detail: '12 matching paths', score: 62 }],
        },
      ],
    },
  ],
};

let demoIgnoredPairs: { gameId: string; entry: WhitelistEntry }[] = [];
let resolvedGroupIds = new Set<string>();

export function getDemoDupReport(gameId: string): DupScanReport | null {
  if (gameId !== demoDupScanReport.gameId) return null;
  const groups = demoDupScanReport.groups.filter((g) => !resolvedGroupIds.has(g.groupId));
  return {
    ...demoDupScanReport,
    totalGroups: groups.length,
    totalMembers: groups.reduce((acc, g) => acc + g.members.length, 0),
    groups,
  };
}

export function getDemoDupMemberContexts(gameId: string): DupMemberContext[] {
  if (gameId !== demoDupScanReport.gameId) return [];
  return [
    {
      folderKey:
        canonicalPathKey('Characters\\Nekomata\\Streetwear') ?? 'Characters\\Nekomata\\Streetwear',
      modId: 'demo-mod-1',
      collectionNames: ['Main Hollow Zero', 'Safe Casual'],
    },
    {
      folderKey:
        canonicalPathKey('Environment\\Lumina Square\\Recolor') ??
        'Environment\\Lumina Square\\Recolor',
      modId: 'demo-mod-lumina-recolor',
      collectionNames: ['Environment Pack'],
    },
  ];
}

export function inspectDemoDupGroup(gameId: string, groupId: string): DupGroupInspection {
  const report = getDemoDupReport(gameId);
  const group =
    report?.groups.find((item) => item.groupId === groupId) ?? demoDupScanReport.groups[0]!;
  const contexts = getDemoDupMemberContexts(gameId);
  const members = group.members.map((member) => {
    const key = canonicalPathKey(member.folderPath) ?? member.folderPath;
    const baseName = member.folderPath.split(/[\\/]/).pop() ?? member.displayName;
    const ctx = contexts.find(
      (c) => c.folderKey === key || (member.modId && c.modId === member.modId),
    );
    return {
      folderPath: member.folderPath,
      displayName: member.displayName,
      isEnabled: !isDisabledName(baseName),
      collectionNames: ctx?.collectionNames ?? [],
      totalSizeBytes: member.totalSizeBytes,
      fileCount: member.fileCount,
      modifiedAt: Date.now() - 86_400_000,
    };
  });
  const sharedBytes = Math.min(...members.map((m) => m.totalSizeBytes));
  const files =
    group.confidenceScore === 100
      ? [
          {
            relPath: 'mod.ini',
            status: 'identical' as const,
            memberSizes: members.map(() => 2048),
            note: null,
          },
          {
            relPath: 'diffuse.dds',
            status: 'identical' as const,
            memberSizes: members.map(() => sharedBytes - 2048),
            note: null,
          },
        ]
      : [
          {
            relPath: 'mod.ini',
            status: 'modified' as const,
            memberSizes: members.map((_, idx) => 1024 + idx * 128),
            note: null,
          },
          {
            relPath: 'preview_alt.png',
            status: 'unique' as const,
            memberSizes: members.map((_, idx) => (idx === 0 ? 524_288 : null)),
            note: null,
          },
          {
            relPath: 'Textures/shared_diffuse.dds',
            status: 'movedOrRenamed' as const,
            memberSizes: members.map((_, idx) => (idx === 0 ? 8_388_608 : null)),
            note: 'B: shared_diffuse.dds',
          },
          {
            relPath: 'shared_mesh.ib',
            status: 'identical' as const,
            memberSizes: members.map(() => Math.max(0, sharedBytes - 526_000)),
            note: null,
          },
        ];
  return {
    groupId: group.groupId,
    confidenceScore: group.confidenceScore,
    canHardlink: group.confidenceScore === 100,
    hardlinkBlockReason:
      group.confidenceScore === 100 ? null : 'Hardlinks require a 100% exact BLAKE3 match',
    sharedExactBytes:
      group.confidenceScore === 100 ? sharedBytes : Math.max(0, sharedBytes - 526_000),
    members,
    files,
  };
}

const resolvedInternalAssetIds = new Set<string>();

const DEMO_INTERNAL_ASSETS: DupInternalAssetGroup[] = [
  {
    groupId: 'demo-internal-1',
    modId: 'demo-mod-1',
    modDisplayName: 'Nekomata Streetwear (Multi-Variant)',
    modFolderPath: 'Characters\\Nekomata\\Streetwear',
    isSafe: true,
    fileSizeBytes: 67_108_864,
    wastedBytes: 134_217_728,
    keeperPath: 'Characters\\Nekomata\\Streetwear\\VarA\\body_diffuse.dds',
    duplicatePaths: [
      'Characters\\Nekomata\\Streetwear\\VarB\\body_diffuse.dds',
      'Characters\\Nekomata\\Streetwear\\VarC\\body_diffuse.dds',
    ],
    canHardlink: true,
    hardlinkBlockReason: null,
  },
];

export function scanDemoInternalAssets(gameId: string): DupInternalAssetGroup[] {
  if (gameId !== demoDupScanReport.gameId) return [];
  return DEMO_INTERNAL_ASSETS.filter((item) => !resolvedInternalAssetIds.has(item.groupId));
}

export function hardlinkDemoInternalAsset(keeperPath: string, duplicatePaths: string[]): number {
  const match = DEMO_INTERNAL_ASSETS.find((item) => item.keeperPath === keeperPath);
  if (match) {
    resolvedInternalAssetIds.add(match.groupId);
  }
  return duplicatePaths.length;
}

export function resolveDemoDupBatch(requests: ResolutionRequest[]): ResolutionSummary {
  const grouped = new Set(requests.map((r) => r.groupId));
  for (const req of requests) {
    if (req.action === 'ignore') {
      demoIgnoredPairs.push({
        gameId: demoDupScanReport.gameId,
        entry: {
          id: `demo-ignore-${demoIgnoredPairs.length + 1}`,
          folderAId: req.folderA,
          folderBId: req.folderB,
          folderAName: req.folderA.split(/[\\/]/).pop() ?? req.folderA,
          folderBName: req.folderB.split(/[\\/]/).pop() ?? req.folderB,
          reason: 'Manual duplicate ignore',
          ignoredAt: new Date().toISOString(),
        },
      });
    }
  }
  for (const id of grouped) {
    resolvedGroupIds.add(id);
  }
  return {
    total: requests.length,
    successful: requests.length,
    failed: 0,
    errors: [],
  };
}

export function getDemoIgnoredPairs(gameId: string): WhitelistEntry[] {
  return demoIgnoredPairs.filter((item) => item.gameId === gameId).map((item) => item.entry);
}

export function removeDemoIgnoredPair(entryId: string): void {
  demoIgnoredPairs = demoIgnoredPairs.filter((item) => item.entry.id !== entryId);
}

export function startDemoDupScan(
  gameId: string,
  channel?: { onmessage?: (event: DupScanEvent) => void },
): void {
  resolvedGroupIds = new Set<string>();
  const report = getDemoDupReport(gameId);
  const scanId = `demo-scan-${Date.now()}`;
  const totalFolders = report ? report.totalMembers : 0;
  channel?.onmessage?.({
    event: 'started',
    data: { scanId, gameId, totalFolders },
  });
  channel?.onmessage?.({
    event: 'progress',
    data: {
      scanId,
      processedFolders: totalFolders,
      totalFolders,
      currentFolder: 'Done',
      percent: 100,
    },
  });
  channel?.onmessage?.({
    event: 'finished',
    data: {
      scanId,
      totalGroups: report?.totalGroups ?? 0,
      totalMembers: report?.totalMembers ?? 0,
    },
  });
}
