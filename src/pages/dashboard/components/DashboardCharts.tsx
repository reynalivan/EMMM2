import {
  Bar,
  BarChart,
  Cell,
  Legend,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import { useTranslation } from 'react-i18next';
import type { DashboardPayload } from '../model/dashboard';

interface DashboardChartsProps {
  stats: DashboardPayload['stats'];
  categoryDistribution: DashboardPayload['category_distribution'];
  gameDistribution: DashboardPayload['game_distribution'];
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

export function DashboardCharts({
  stats,
  categoryDistribution,
  gameDistribution,
}: DashboardChartsProps) {
  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)] lg:gap-6">
      <CategoryDistributionChart stats={stats} categoryDistribution={categoryDistribution} />
      <GameDistributionChart gameDistribution={gameDistribution} />
    </div>
  );
}

function CategoryDistributionChart({
  stats,
  categoryDistribution,
}: {
  stats: DashboardPayload['stats'];
  categoryDistribution: DashboardPayload['category_distribution'];
}) {
  const { t } = useTranslation(['dashboard']);

  return (
    <div className="card rounded-xl border border-base-content/8 bg-base-200/70">
      <div className="card-body">
        <h2 className="card-title text-sm font-semibold text-base-content/70">
          {t('charts.category_title')}
        </h2>
        <div className="grid min-h-60 gap-3 sm:grid-cols-[minmax(8rem,0.7fr)_minmax(0,1.3fr)] sm:items-center">
          <dl className="grid grid-cols-2 gap-3 sm:grid-cols-1 sm:gap-5">
            <div className="min-w-0">
              <dt className="truncate text-[11px] text-base-content/55">{t('stats.enabled')}</dt>
              <dd className="mt-1 text-xl font-semibold tabular-nums sm:text-2xl">
                {stats.enabled_mods.toLocaleString()}
              </dd>
            </div>
            <div className="min-w-0">
              <dt className="truncate text-[11px] text-base-content/55">{t('stats.disabled')}</dt>
              <dd className="mt-1 text-xl font-semibold tabular-nums sm:text-2xl">
                {stats.disabled_mods.toLocaleString()}
              </dd>
            </div>
          </dl>
          {categoryDistribution.length > 0 ? (
            <div className="h-56 min-w-0 sm:h-60">
              <ResponsiveContainer width="100%" height="100%">
                <PieChart>
                  <Pie
                    data={categoryDistribution}
                    cx="50%"
                    cy="50%"
                    innerRadius={48}
                    outerRadius={78}
                    paddingAngle={4}
                    dataKey="count"
                    nameKey="category"
                    isAnimationActive={false}
                  >
                    {categoryDistribution.map(({ category }, index) => (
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
            <div className="flex h-56 items-center justify-center text-base-content/40 sm:h-60">
              {t('charts.no_mod_data')}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function GameDistributionChart({
  gameDistribution,
}: {
  gameDistribution: DashboardPayload['game_distribution'];
}) {
  const { t } = useTranslation(['dashboard']);

  return (
    <div className="card rounded-xl border border-base-content/8 bg-base-200/70">
      <div className="card-body">
        <h2 className="card-title text-sm font-semibold text-base-content/70">
          {t('charts.game_title')}
        </h2>
        {gameDistribution.length > 0 ? (
          <div className="h-64">
            <ResponsiveContainer width="100%" height="100%">
              <BarChart data={gameDistribution} margin={{ top: 5, right: 10, left: 0, bottom: 5 }}>
                <XAxis
                  dataKey="game_name"
                  tick={{ fontSize: 12, fill: 'var(--color-base-content)', opacity: 0.65 }}
                  axisLine={false}
                  tickLine={false}
                />
                <YAxis
                  allowDecimals={false}
                  tick={{ fontSize: 12, fill: 'var(--color-base-content)', opacity: 0.65 }}
                  axisLine={false}
                  tickLine={false}
                />
                <Tooltip
                  cursor={{ fill: 'var(--color-base-content)', fillOpacity: 0.05 }}
                  contentStyle={CHART_TOOLTIP_STYLE}
                  itemStyle={{ color: 'var(--color-base-content)' }}
                />
                <Bar
                  dataKey="count"
                  name={t('charts.series_mods')}
                  radius={[8, 8, 0, 0]}
                  fill="var(--color-primary)"
                  isAnimationActive={false}
                />
              </BarChart>
            </ResponsiveContainer>
          </div>
        ) : (
          <div className="h-64 flex items-center justify-center text-base-content/40">
            {t('charts.no_game_data')}
          </div>
        )}
      </div>
    </div>
  );
}
