import { Sparkles } from 'lucide-react';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { ModPerfTier } from '@/shared/api/tauri/bindings.gen';
import { formatBytes } from '@/shared/lib/utils/formatters';
import type { ModPerfProfileData } from './ModHealthSection';

const PERF_TIER_META: Record<
  ModPerfTier,
  { bars: number; barColor: string; textColor: string; borderColor: string }
> = {
  light: {
    bars: 1,
    barColor: 'bg-success',
    textColor: 'text-success',
    borderColor: 'border-success/30 bg-success/5',
  },
  medium: {
    bars: 2,
    barColor: 'bg-info',
    textColor: 'text-info',
    borderColor: 'border-info/30 bg-info/5',
  },
  heavy: {
    bars: 3,
    barColor: 'bg-warning',
    textColor: 'text-warning',
    borderColor: 'border-warning/35 bg-warning/8',
  },
  overkill: {
    bars: 4,
    barColor: 'bg-error',
    textColor: 'text-error',
    borderColor: 'border-error/40 bg-error/10',
  },
};

function formatPeakLabel(dim: number): string {
  if (dim >= 8192) return '8K';
  if (dim >= 4096) return '4K';
  if (dim >= 2048) return '2K';
  if (dim >= 1024) return '1K';
  return `${dim}px`;
}

function usePerfDetails(perf: ModPerfProfileData) {
  const { t } = useTranslation('preview');
  return useMemo(() => {
    const facts: string[] = [];
    if (perf.peakTextureDim > 0) {
      facts.push(
        t('mod_health.perf.tip_peak', {
          res: formatPeakLabel(perf.peakTextureDim),
          count: perf.textureCount,
        }),
      );
    }
    if (perf.missingMipmapCount > 0) {
      facts.push(t('mod_health.perf.tip_no_mips', { count: perf.missingMipmapCount }));
    }
    if (perf.meshBufferBytes > 0) {
      facts.push(t('mod_health.perf.tip_mesh', { size: formatBytes(perf.meshBufferBytes, 0) }));
    }
    if (perf.iniHookCount > 0) {
      facts.push(t('mod_health.perf.tip_rules', { count: perf.iniHookCount }));
    }
    const savingHint =
      perf.canOptimizeTextures && perf.estSavableVramBytes > 0
        ? t('mod_health.perf.tip_save', { size: formatBytes(perf.estSavableVramBytes, 0) })
        : null;
    const meshOnlyHint =
      perf.tier !== 'light' && !perf.canOptimizeTextures && perf.meshBufferBytes > 0
        ? t('mod_health.perf.mesh_only_hint')
        : null;
    const totalBytes = perf.estVramBytes + perf.meshBufferBytes;
    const desc = t(`mod_health.perf.tier_desc.${perf.tier}`);
    const tooltip = [desc, ...facts, savingHint, meshOnlyHint].filter(Boolean).join('\n');
    return {
      meta: PERF_TIER_META[perf.tier],
      desc,
      facts,
      savingHint,
      meshOnlyHint,
      totalBytes,
      tooltip,
    };
  }, [perf, t]);
}

export function ModPerfBadge({
  perf,
  showOptimize,
  onOptimize,
}: {
  perf: ModPerfProfileData;
  showOptimize: boolean;
  onOptimize: () => void;
}) {
  const { t } = useTranslation('preview');
  const { meta, savingHint, totalBytes, tooltip } = usePerfDetails(perf);

  return (
    <>
      <span
        className={`inline-flex shrink-0 items-center gap-1 rounded-md border px-1.5 py-0.5 text-[11px] font-medium ${meta.borderColor} ${meta.textColor}`}
        title={tooltip}
        data-testid="mod-perf-badge"
        data-perf-tier={perf.tier}
      >
        <span className="inline-flex items-end gap-[2px]" aria-hidden="true">
          {[1, 2, 3, 4].map((level) => (
            <span
              key={level}
              className={`w-[3px] rounded-xs ${
                level === 1 ? 'h-1.5' : level === 2 ? 'h-2' : level === 3 ? 'h-2.5' : 'h-3'
              } ${level <= meta.bars ? meta.barColor : 'bg-base-content/15'}`}
            />
          ))}
        </span>
        <span>{t(`mod_health.perf.tier.${perf.tier}`)}</span>
        {totalBytes > 0 && (
          <span className="font-mono text-[10px] opacity-80">~{formatBytes(totalBytes, 0)}</span>
        )}
      </span>
      {showOptimize && (
        <button
          type="button"
          className="btn btn-xs btn-outline btn-primary h-6 min-h-6 gap-1 px-2 text-[11px]"
          onClick={onOptimize}
          title={savingHint ?? t('mod_health.perf.optimize_btn')}
        >
          <Sparkles size={11} aria-hidden="true" />
          {t('mod_health.perf.optimize_btn')}
        </button>
      )}
    </>
  );
}

export function ModPerfSummaryCard({
  perf,
  canOptimize,
  onOptimize,
}: {
  perf: ModPerfProfileData;
  canOptimize: boolean;
  onOptimize: () => void;
}) {
  const { t } = useTranslation('preview');
  const { meta, desc, facts, savingHint, meshOnlyHint, totalBytes } = usePerfDetails(perf);

  return (
    <div
      className={`flex flex-wrap items-center justify-between gap-2 rounded-lg border p-3 text-xs ${meta.borderColor}`}
    >
      <div className="space-y-1">
        <div className={`flex items-center gap-1.5 font-semibold ${meta.textColor}`}>
          <span>{t(`mod_health.perf.tier.${perf.tier}`)}</span>
          {totalBytes > 0 && <span className="font-mono">~{formatBytes(totalBytes, 0)}</span>}
        </div>
        <p className="text-base-content/75">{desc}</p>
        {facts.length > 0 && (
          <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-base-content/65">
            {facts.map((fact) => (
              <span key={fact}>{fact}</span>
            ))}
          </div>
        )}
        {savingHint && <p className="text-success">{savingHint}</p>}
        {meshOnlyHint && <p className="text-warning">{meshOnlyHint}</p>}
      </div>
      {canOptimize && (
        <button type="button" className="btn btn-primary btn-xs gap-1" onClick={onOptimize}>
          <Sparkles size={12} aria-hidden="true" />
          {t('mod_health.perf.optimize_btn')}
        </button>
      )}
    </div>
  );
}
