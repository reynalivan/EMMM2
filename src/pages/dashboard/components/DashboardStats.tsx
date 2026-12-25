import { AlertTriangle, ArrowUpRight, Copy, Layers, Package, ShieldCheck } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { DashboardStats as DashboardStatsPayload } from '../model/dashboard';
import { formatBytes } from '@/shared/lib/utils/formatters';

interface DashboardStatsProps {
  stats: DashboardStatsPayload;
  selectedGameLabel: string | null;
  selectedGameModCount: number | null;
  diagnosticsAttention: number | null;
  diagnosticsLoading?: boolean;
  duplicateWasteBytes: number;
  storageEstimateStatus: 'checking' | 'ready' | 'failed';
  onOpenCollections: () => void;
  onOpenStorageOptimizer: () => void;
  onOpenDiagnostics?: () => void;
}

export function DashboardStats({
  stats,
  selectedGameLabel,
  selectedGameModCount,
  diagnosticsAttention,
  diagnosticsLoading = false,
  duplicateWasteBytes,
  storageEstimateStatus,
  onOpenCollections,
  onOpenStorageOptimizer,
  onOpenDiagnostics,
}: DashboardStatsProps) {
  const { t } = useTranslation('dashboard');
  const isHealthy = diagnosticsAttention === 0;
  const hasIssues = diagnosticsAttention !== null && diagnosticsAttention > 0;

  return (
    <section aria-label={t('sections.mod_library')}>
      <div className="rounded-2xl border border-base-content/10 bg-base-200/40 p-3">
        <div className="grid gap-3 xl:grid-cols-[minmax(11rem,0.8fr)_3fr] xl:items-stretch">
          <div
            className="flex min-w-0 items-center gap-3 rounded-lg bg-base-100/50 px-3 py-2.5 xl:border-r xl:border-base-content/10 xl:pr-4"
            aria-readonly="true"
          >
            <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg bg-base-content/8 text-base-content/65">
              <Package size={21} strokeWidth={1.75} aria-hidden="true" />
            </span>
            <div className="min-w-0">
              <div
                className="truncate text-sm font-semibold text-base-content"
                title={
                  selectedGameLabel
                    ? t('stats.game_mods', { game: selectedGameLabel })
                    : t('activity.no_game')
                }
              >
                {selectedGameLabel
                  ? t('stats.game_mods', { game: selectedGameLabel })
                  : t('activity.no_game')}
              </div>
              <div className="mt-1 text-2xl font-semibold leading-none tabular-nums">
                {selectedGameModCount === null ? '—' : selectedGameModCount.toLocaleString()}
              </div>
            </div>
          </div>

          <div className="grid min-w-0 grid-cols-1 gap-2 sm:grid-cols-3">
            <StatTile
              title={t('stats.collections')}
              value={stats.total_collections.toLocaleString()}
              icon={<Layers size={16} aria-hidden="true" />}
              onClick={onOpenCollections}
              accent="muted"
            />
            <StatTile
              title={t('stats.diagnostics_title')}
              value={
                diagnosticsAttention === null
                  ? '—'
                  : isHealthy
                    ? t('stats.diagnostics_healthy')
                    : t('stats.diagnostics_issues', { count: diagnosticsAttention })
              }
              valueNode={
                diagnosticsLoading && diagnosticsAttention === null ? (
                  <span
                    className="skeleton inline-block h-5 w-20 align-middle rounded"
                    aria-hidden="true"
                  />
                ) : undefined
              }
              icon={
                isHealthy ? (
                  <ShieldCheck size={16} aria-hidden="true" />
                ) : (
                  <AlertTriangle size={16} aria-hidden="true" />
                )
              }
              onClick={onOpenDiagnostics}
              accent={isHealthy ? 'success' : hasIssues ? 'warning' : 'muted'}
            />
            <StatTile
              title={t('stats.potential_recovery')}
              value={
                storageEstimateStatus === 'ready' || duplicateWasteBytes > 0
                  ? formatBytes(duplicateWasteBytes)
                  : t(
                      storageEstimateStatus === 'failed'
                        ? 'stats.storage_check_failed'
                        : 'stats.storage_checking',
                    )
              }
              icon={<Copy size={16} aria-hidden="true" />}
              onClick={onOpenStorageOptimizer}
              accent="muted"
            />
          </div>
        </div>
      </div>
    </section>
  );
}

function StatTile({
  title,
  value,
  valueNode,
  icon,
  onClick,
  accent = 'primary',
}: {
  title: string;
  value: string;
  valueNode?: ReactNode;
  icon: ReactNode;
  onClick?: () => void;
  accent?: 'primary' | 'warning' | 'success' | 'muted';
}) {
  const iconClass =
    accent === 'warning'
      ? 'shrink-0 text-warning'
      : accent === 'success'
        ? 'shrink-0 text-success'
        : accent === 'muted'
          ? 'shrink-0 text-base-content/55'
          : 'shrink-0 text-primary';
  const content = (
    <>
      <div className="flex min-w-0 items-center gap-2 text-xs font-medium text-base-content/70">
        <span className={iconClass}>{icon}</span>
        <span className="truncate">{title}</span>
        {onClick && (
          <ArrowUpRight
            size={13}
            className="ml-auto shrink-0 text-base-content/40"
            aria-hidden="true"
          />
        )}
      </div>
      <div className="mt-1 truncate text-lg font-semibold leading-tight tabular-nums" title={value}>
        {valueNode ?? value}
      </div>
    </>
  );

  if (onClick) {
    return (
      <button
        type="button"
        className="min-w-0 rounded-lg border border-base-content/10 bg-base-100/65 p-2.5 text-left transition-colors hover:border-base-content/20 hover:bg-base-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2"
        onClick={onClick}
      >
        {content}
      </button>
    );
  }

  return (
    <div className="min-w-0 rounded-lg border border-base-content/10 bg-base-100/65 p-2.5 text-left">
      {content}
    </div>
  );
}
