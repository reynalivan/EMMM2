import type {
  ModAssetEntry as BackendAssetEntry,
  ModControl as BackendControl,
  ModHealthIssue as BackendHealthIssue,
  ModHealthReport,
  ModPerfProfile as BackendPerfProfile,
} from '@/shared/api/tauri/bindings.gen';
import type {
  ModHealthAssetCategory,
  ModHealthAssetEntry,
  ModHealthControl,
  ModHealthIssue,
  ModHealthPanelData,
  ModHealthSupportLevel,
  ModPerfProfileData,
} from '../components/ModHealthSection';

export type ModHealthReportData = ModHealthReport;

function toSupportLevel(level: ModHealthReport['support_level']): ModHealthSupportLevel {
  if (level === 'supported') return 'full';
  if (level === 'experimental') return 'experimental';
  return 'baseline';
}

function toControl(control: BackendControl): ModHealthControl {
  return {
    kind: control.kind === 'shape_variable' ? 'shape' : control.kind,
    name: control.variable ?? control.section,
    key: control.key,
    back: control.back,
    values: control.values,
    defaultValue: control.default_value,
  };
}

function toIssue(issue: BackendHealthIssue): ModHealthIssue {
  return {
    severity: issue.severity,
    code: issue.code,
    message: issue.message,
    filePath: issue.file_path,
    line: issue.line,
  };
}

function toAssetEntries(report: ModHealthReport): ModHealthAssetEntry[] {
  const categories: Array<[ModHealthAssetCategory, BackendAssetEntry[]]> = [
    ['referenced', report.manifest.referenced],
    ['inactive_only', report.manifest.inactive_only],
    ['orphan', report.manifest.orphan],
    ['external_reference', report.manifest.external_reference],
  ];

  return categories.flatMap(([category, entries]) =>
    entries.map((entry) => ({
      category,
      relativePath: entry.relative_path,
      sizeBytes: entry.size_bytes,
      sourceFiles: entry.source_files,
      assetRole: entry.asset_role ?? null,
    })),
  );
}

function toPerfProfile(profile: BackendPerfProfile | null | undefined): ModPerfProfileData | null {
  if (!profile) return null;
  return {
    tier: profile.tier,
    estVramBytes: profile.est_vram_bytes,
    meshBufferBytes: profile.mesh_buffer_bytes,
    textureCount: profile.texture_count,
    largeTextureCount: profile.large_texture_count,
    missingMipmapCount: profile.missing_mipmap_count,
    peakTextureDim: profile.peak_texture_dim,
    iniHookCount: profile.ini_hook_count,
    canOptimizeTextures: profile.can_optimize_textures,
    recommendedMaxDim: profile.recommended_max_dim,
    estSavableVramBytes: profile.est_savable_vram_bytes,
  };
}

export function toModHealthPanelData(report: ModHealthReport): ModHealthPanelData {
  const { counts } = report.manifest;

  return {
    supportLevel: toSupportLevel(report.support_level),
    issues: report.issues.map(toIssue),
    assets: {
      referenced: counts.referenced,
      inactiveOnly: counts.inactive_only,
      orphan: counts.orphan,
      externalReference: counts.external_reference,
    },
    assetEntries: toAssetEntries(report),
    controls: report.controls.map(toControl),
    perfProfile: toPerfProfile(report.perf_profile),
  };
}
