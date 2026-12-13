import { CheckCircle2, CircleMinus, Heart, Pin } from 'lucide-react';
import { Cell, Legend, Pie, PieChart, ResponsiveContainer, Tooltip } from 'recharts';
import { useTranslation } from 'react-i18next';
import type { DashboardPayload } from '../model/dashboard';

interface DashboardChartsProps {
  stats: DashboardPayload['stats'];
  categoryDistribution: DashboardPayload['category_distribution'];
}

/**
 * Charts read the live daisyUI theme tokens. The previous hard-coded JS palettes
 * were a third copy of the colours (after the two @plugin blocks in App.css) and
 * had already drifted out of sync with them, which is how light and dark ended up
 * with different semantic hues. `neutral` is deliberately not in the series — it
 * is a near-black brand neutral in both themes and vanished against the card.
 */
const CATEGORY_SERIES = [
  'var(--color-primary)',
  'color-mix(in srgb, var(--color-base-content) 72%, var(--color-base-200))',
  'color-mix(in srgb, var(--color-base-content) 54%, var(--color-base-200))',
  'color-mix(in srgb, var(--color-base-content) 36%, var(--color-base-200))',
  'color-mix(in srgb, var(--color-base-content) 18%, var(--color-base-200))',
];

const CHART_TOOLTIP_STYLE = {
  backgroundColor: 'var(--color-base-200)',
  border: '1px solid var(--color-base-300)',
  borderRadius: '0.5rem',
  fontSize: '0.875rem',
  boxShadow: 'none',
};

export function DashboardCharts({ stats, categoryDistribution }: DashboardChartsProps) {
  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)] lg:gap-6">
      <CategoryDistributionChart categoryDistribution={categoryDistribution} />
      <ModStatusStatistics stats={stats} />
    </div>
  );
}

function CategoryDistributionChart({
  categoryDistribution,
}: {
  categoryDistribution: DashboardPayload['category_distribution'];
}) {
  const { t } = useTranslation(['dashboard']);
  const chartData = categoryDistribution.map((slice) => ({
    ...slice,
    category:
      slice.category === 'Unassigned object' ? t('charts.unassigned_objects') : slice.category,
  }));

  return (
    <div className="card rounded-xl border border-base-content/8 bg-base-200/70">
      <div className="card-body">
        <div className="flex items-center justify-between gap-4">
          <h2 className="card-title text-sm font-semibold text-base-content/70">
            {t('charts.category_title')}
          </h2>
        </div>
        {categoryDistribution.length > 0 ? (
          <div className="h-60 min-w-0 sm:h-64">
            <ResponsiveContainer width="100%" height="100%">
              <PieChart>
                <Pie
                  data={chartData}
                  cx="50%"
                  cy="50%"
                  innerRadius={48}
                  outerRadius={78}
                  paddingAngle={4}
                  dataKey="count"
                  nameKey="category"
                  isAnimationActive={false}
                >
                  {chartData.map(({ category }, index) => (
                    <Cell
                      key={category}
                      fill={CATEGORY_SERIES[index % CATEGORY_SERIES.length]}
                      stroke="var(--color-base-100)"
                      strokeWidth={2}
                    />
                  ))}
                </Pie>
                <Tooltip
                  contentStyle={CHART_TOOLTIP_STYLE}
                  itemStyle={{ color: 'var(--color-base-content)' }}
                />
                <Legend
                  verticalAlign="bottom"
                  height={36}
                  wrapperStyle={{ fontSize: 12, color: 'var(--color-base-content)' }}
                />
              </PieChart>
            </ResponsiveContainer>
          </div>
        ) : (
          <div className="flex h-60 items-center justify-center text-base-content/40 sm:h-64">
            {t('charts.no_mod_data')}
          </div>
        )}
      </div>
    </div>
  );
}

function ModStatusStatistics({ stats }: { stats: DashboardPayload['stats'] }) {
  const { t } = useTranslation(['dashboard']);
  const totalStatusCount = stats.enabled_mods + stats.disabled_mods;
  const enabledShare =
    totalStatusCount === 0 ? 0 : Math.round((stats.enabled_mods / totalStatusCount) * 100);

  return (
    <section className="flex h-full flex-col rounded-xl border border-base-content/8 bg-base-200/70 p-5 sm:p-6">
      <h2 className="text-sm font-semibold text-base-content/70">{t('stats.mod_status')}</h2>
      <dl className="mt-4 grid grid-cols-2 gap-3">
        <div className="rounded-xl border border-base-content/8 bg-base-100/55 p-4">
          <dt className="flex items-center gap-2 text-sm font-medium text-base-content/70">
            <CheckCircle2 size={17} className="text-primary" aria-hidden="true" />
            {t('stats.enabled')}
          </dt>
          <dd className="mt-3 text-3xl font-semibold leading-none tabular-nums">
            {stats.enabled_mods.toLocaleString()}
          </dd>
        </div>
        <div className="rounded-xl border border-base-content/8 bg-base-100/55 p-4">
          <dt className="flex items-center gap-2 text-sm font-medium text-base-content/70">
            <CircleMinus size={17} className="text-base-content/45" aria-hidden="true" />
            {t('stats.disabled')}
          </dt>
          <dd className="mt-3 text-3xl font-semibold leading-none tabular-nums">
            {stats.disabled_mods.toLocaleString()}
          </dd>
        </div>
      </dl>
      <div className="mt-5">
        <div className="flex items-center justify-between gap-3 text-xs">
          <span className="text-base-content/60">{t('stats.enabled_share')}</span>
          <span className="font-semibold tabular-nums text-base-content/80">{enabledShare}%</span>
        </div>
        <div
          className="mt-2 flex h-2 overflow-hidden rounded-full bg-base-content/10"
          role="progressbar"
          aria-label={t('stats.enabled_share')}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={enabledShare}
        >
          <div
            className="rounded-full bg-primary transition-none"
            style={{ width: `${enabledShare}%` }}
          />
        </div>
      </div>
      <dl className="mt-auto grid grid-cols-2 gap-3 border-t border-base-content/8 pt-5">
        <div className="flex min-w-0 items-center gap-3 rounded-lg bg-base-100/35 px-3 py-2.5">
          <Heart size={17} className="shrink-0 text-rose-400" aria-hidden="true" />
          <div className="min-w-0">
            <dt className="truncate text-xs text-base-content/60">{t('stats.favorite_mods')}</dt>
            <dd className="mt-1 font-semibold leading-tight tabular-nums">
              {stats.favorite_mods.toLocaleString()}
            </dd>
          </div>
        </div>
        <div className="flex min-w-0 items-center gap-3 rounded-lg bg-base-100/35 px-3 py-2.5">
          <Pin size={17} className="shrink-0 text-base-content/55" aria-hidden="true" />
          <div className="min-w-0">
            <dt className="truncate text-xs text-base-content/60">{t('stats.pinned_objects')}</dt>
            <dd className="mt-1 font-semibold leading-tight tabular-nums">
              {stats.pinned_objects.toLocaleString()}
            </dd>
          </div>
        </div>
      </dl>
    </section>
  );
}
