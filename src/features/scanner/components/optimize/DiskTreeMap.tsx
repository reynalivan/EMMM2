import { ChevronRight, CornerLeftUp, FolderOpen, Trash2 } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ModSpaceEntryDto } from '@/shared/api/tauri/bindings.gen';
import { formatBytes } from '@/shared/lib/utils/formatters';

export type DiskTreeMetric = 'total' | 'dds' | 'buf';

const LARGE_MOD_BYTES = 100 * 1024 * 1024;
const MAX_ROOT_GROUPS = 14;
const MAX_NESTED_TILES = 10;
const MAX_FLAT_TILES = 36;

interface LayoutInput {
  id: string;
  value: number;
}

interface LayoutRect {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

interface FolderGroup {
  key: string;
  label: string;
  mods: ModSpaceEntryDto[];
  value: number;
  totalBytes: number;
  ddsBytes: number;
  bufBytes: number;
  disabledBytes: number;
  disabledCount: number;
}

interface DiskTreeMapProps {
  mods: ModSpaceEntryDto[];
  onOpenFolder: (folderPath: string) => void;
  onRequestDelete: (entry: ModSpaceEntryDto) => void;
  busyPath?: string | null;
}

function getMetricBytes(mod: ModSpaceEntryDto, metric: DiskTreeMetric): number {
  if (metric === 'dds') return mod.ddsBytes;
  if (metric === 'buf') return mod.bufBytes;
  return mod.totalBytes;
}

function getGroupKey(relativePath: string): string {
  const normalized = relativePath.replace(/\\/g, '/').replace(/^\/+/, '');
  const parts = normalized.split('/').filter(Boolean);
  if (parts.length <= 1) return '(Root)';
  return parts[0].replace(/^DISABLED\s+/i, '').trim() || '(Root)';
}

/**
 * Simple deterministic squarified treemap layout using percentage coords (0..100).
 * Keeps tiles close to square so labels stay readable across responsive widths.
 */
function layoutBinary(
  items: LayoutInput[],
  x: number,
  y: number,
  w: number,
  h: number,
): LayoutRect[] {
  if (items.length === 0 || w <= 0 || h <= 0) return [];
  if (items.length === 1) {
    return [{ id: items[0].id, x, y, w, h }];
  }

  const total = items.reduce((sum, item) => sum + item.value, 0);
  if (total <= 0) return [];

  let splitIndex = 1;
  let running = items[0].value;
  const half = total / 2;
  while (
    splitIndex < items.length - 1 &&
    Math.abs(running + items[splitIndex].value - half) < Math.abs(running - half)
  ) {
    running += items[splitIndex].value;
    splitIndex += 1;
  }

  const leftItems = items.slice(0, splitIndex);
  const rightItems = items.slice(splitIndex);
  const ratio = running / total;

  if (w >= h) {
    const leftW = w * ratio;
    return [
      ...layoutBinary(leftItems, x, y, leftW, h),
      ...layoutBinary(rightItems, x + leftW, y, w - leftW, h),
    ];
  }

  const topH = h * ratio;
  return [
    ...layoutBinary(leftItems, x, y, w, topH),
    ...layoutBinary(rightItems, x, y + topH, w, h - topH),
  ];
}

function computeTreemap(
  items: LayoutInput[],
  width: number,
  height: number,
): Map<string, LayoutRect> {
  const positive = items.filter((item) => item.value > 0).sort((a, b) => b.value - a.value);
  const rects = layoutBinary(positive, 0, 0, width, height);
  return new Map(rects.map((rect) => [rect.id, rect]));
}

function getTileStyle(isDisabled: boolean, isLarge: boolean): string {
  if (isDisabled) {
    return 'border-warning/45 bg-warning/18 hover:border-warning/80 hover:bg-warning/28 text-base-content';
  }
  if (isLarge) {
    return 'border-error/40 bg-error/14 hover:border-error/75 hover:bg-error/22 text-base-content';
  }
  return 'border-primary/35 bg-primary/14 hover:border-primary/70 hover:bg-primary/24 text-base-content';
}

const DISABLED_HATCH_STYLE = {
  backgroundImage:
    'repeating-linear-gradient(-45deg, transparent, transparent 6px, oklch(var(--wa) / 0.14) 6px, oklch(var(--wa) / 0.14) 10px)',
} as const;

export function DiskTreeMap({
  mods,
  onOpenFolder,
  onRequestDelete,
  busyPath = null,
}: DiskTreeMapProps) {
  const { t } = useTranslation(['scanner', 'common']);
  const [metric, setMetric] = useState<DiskTreeMetric>('total');
  const [activeGroupKey, setActiveGroupKey] = useState<string | null>(null);
  const [selectedMod, setSelectedMod] = useState<ModSpaceEntryDto | null>(null);
  const [hoveredInfo, setHoveredInfo] = useState<{
    title: string;
    subtitle: string;
    bytes: number;
    isDisabled?: boolean;
  } | null>(null);

  const groups = useMemo<FolderGroup[]>(() => {
    const map = new Map<string, FolderGroup>();
    for (const mod of mods) {
      const value = getMetricBytes(mod, metric);
      if (value <= 0) continue;
      const key = getGroupKey(mod.relativePath);
      const existing = map.get(key);
      if (existing) {
        existing.mods.push(mod);
        existing.value += value;
        existing.totalBytes += mod.totalBytes;
        existing.ddsBytes += mod.ddsBytes;
        existing.bufBytes += mod.bufBytes;
        if (!mod.isEnabled) {
          existing.disabledBytes += mod.totalBytes;
          existing.disabledCount += 1;
        }
      } else {
        map.set(key, {
          key,
          label: key,
          mods: [mod],
          value,
          totalBytes: mod.totalBytes,
          ddsBytes: mod.ddsBytes,
          bufBytes: mod.bufBytes,
          disabledBytes: mod.isEnabled ? 0 : mod.totalBytes,
          disabledCount: mod.isEnabled ? 0 : 1,
        });
      }
    }
    const sorted = Array.from(map.values()).sort((a, b) => b.value - a.value);
    for (const group of sorted) {
      group.mods.sort((a, b) => getMetricBytes(b, metric) - getMetricBytes(a, metric));
    }
    return sorted;
  }, [metric, mods]);

  const activeGroup = useMemo(
    () => (activeGroupKey ? (groups.find((g) => g.key === activeGroupKey) ?? null) : null),
    [activeGroupKey, groups],
  );

  const rootLayout = useMemo(() => {
    const visibleGroups = groups.slice(0, MAX_ROOT_GROUPS);
    const rects = computeTreemap(
      visibleGroups.map((g) => ({ id: g.key, value: g.value })),
      100,
      100,
    );
    const hiddenCount = Math.max(0, groups.length - visibleGroups.length);
    return { visibleGroups, rects, hiddenCount };
  }, [groups]);

  const nestedLayouts = useMemo(() => {
    const map = new Map<
      string,
      { nestedMods: ModSpaceEntryDto[]; rects: Map<string, LayoutRect> }
    >();
    for (const group of rootLayout.visibleGroups) {
      const nestedMods = group.mods.slice(0, MAX_NESTED_TILES);
      const rects = computeTreemap(
        nestedMods.map((m) => ({ id: m.folderPath, value: getMetricBytes(m, metric) })),
        100,
        100,
      );
      map.set(group.key, { nestedMods, rects });
    }
    return map;
  }, [metric, rootLayout.visibleGroups]);

  const flatLayout = useMemo(() => {
    if (!activeGroup) return null;
    const visibleMods = activeGroup.mods.slice(0, MAX_FLAT_TILES);
    const rects = computeTreemap(
      visibleMods.map((m) => ({ id: m.folderPath, value: getMetricBytes(m, metric) })),
      100,
      100,
    );
    const hiddenCount = Math.max(0, activeGroup.mods.length - visibleMods.length);
    return { visibleMods, rects, hiddenCount };
  }, [activeGroup, metric]);

  const totalMetricBytes = useMemo(() => groups.reduce((sum, g) => sum + g.value, 0), [groups]);

  const activeSelected = useMemo(() => {
    if (!selectedMod) return null;
    return mods.find((m) => m.folderPath === selectedMod.folderPath) ?? null;
  }, [mods, selectedMod]);

  return (
    <div className="space-y-2.5">
      {/* Top toolbar: breadcrumb + metric mode */}
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-200/45 px-3 py-2">
        <div className="flex min-w-0 items-center gap-1.5 text-xs">
          {activeGroup && (
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
              aria-label={t('scanner:optimizer.optimize.space.treemap_go_up', 'Go up')}
              onClick={() => {
                setActiveGroupKey(null);
                setSelectedMod(null);
              }}
            >
              <CornerLeftUp size={13} aria-hidden="true" />
            </button>
          )}
          <button
            type="button"
            className={`font-medium transition-colors ${
              activeGroup ? 'text-base-content/65 hover:text-base-content' : 'text-base-content'
            }`}
            onClick={() => {
              setActiveGroupKey(null);
              setSelectedMod(null);
            }}
          >
            {t('scanner:optimizer.optimize.space.treemap_mods', 'Mods')}
          </button>
          {activeGroup && (
            <>
              <ChevronRight size={13} className="text-base-content/40" aria-hidden="true" />
              <span className="truncate font-semibold text-base-content">{activeGroup.label}</span>
            </>
          )}
          <span className="ml-1.5 font-mono text-[11px] tabular-nums text-base-content/55">
            {formatBytes(activeGroup ? activeGroup.value : totalMetricBytes)}
          </span>
        </div>

        <div className="flex items-center gap-1 rounded-md border border-base-content/10 bg-base-100/70 p-0.5">
          {(
            [
              ['total', 'Size'],
              ['dds', 'DDS'],
              ['buf', 'BUF'],
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              aria-pressed={metric === key}
              onClick={() => setMetric(key)}
              className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                metric === key
                  ? 'bg-primary text-primary-content'
                  : 'text-base-content/65 hover:text-base-content'
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      {/* Legend */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-0.5 text-[11px] text-base-content/65">
        <div className="flex flex-wrap items-center gap-3">
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2.5 w-2.5 rounded-[2px] border border-primary/50 bg-primary/20"
              aria-hidden="true"
            />
            {t('scanner:optimizer.optimize.space.filter_active', 'Active')}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2.5 w-2.5 rounded-[2px] border border-warning/60 bg-warning/25"
              style={DISABLED_HATCH_STYLE}
              aria-hidden="true"
            />
            {t(
              'scanner:optimizer.optimize.space.treemap_disabled_legend',
              'Disabled (reclaimable)',
            )}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2.5 w-2.5 rounded-[2px] border border-error/55 bg-error/20"
              aria-hidden="true"
            />
            {t('scanner:optimizer.optimize.space.treemap_large_legend', 'Over 100 MB')}
          </span>
        </div>
        {hoveredInfo ? (
          <span className="truncate font-mono text-[11px] text-base-content/80">
            {hoveredInfo.title} · {formatBytes(hoveredInfo.bytes)}
            {hoveredInfo.isDisabled ? ' · Disabled' : ''}
          </span>
        ) : (
          <span className="text-[11px] text-base-content/50">
            {activeGroup
              ? 'Click a mod tile to inspect or delete'
              : 'Click a folder group to zoom in'}
          </span>
        )}
      </div>

      {/* Treemap canvas */}
      {groups.length === 0 ? (
        <div className="flex h-64 items-center justify-center rounded-xl border border-base-content/10 bg-base-200/20 text-xs text-base-content/55">
          {t('scanner:optimizer.optimize.space.treemap_empty', 'No size data for this filter')}
        </div>
      ) : activeGroup && flatLayout ? (
        <div
          className="relative h-80 w-full overflow-hidden rounded-xl border border-base-content/15 bg-base-300/35 sm:h-96"
          onMouseLeave={() => setHoveredInfo(null)}
        >
          {flatLayout.visibleMods.map((mod) => {
            const rect = flatLayout.rects.get(mod.folderPath);
            if (!rect) return null;
            const value = getMetricBytes(mod, metric);
            const isDisabled = !mod.isEnabled;
            const isLarge = mod.totalBytes >= LARGE_MOD_BYTES;
            const isSelected = activeSelected?.folderPath === mod.folderPath;
            const showLabel = rect.w >= 11 && rect.h >= 12;
            const showSize = rect.w >= 11 && rect.h >= 20;
            return (
              <button
                key={mod.folderPath}
                type="button"
                aria-label={`${mod.modName}, ${formatBytes(value)}, ${isDisabled ? 'Disabled' : 'Active'}`}
                onMouseEnter={() =>
                  setHoveredInfo({
                    title: mod.modName,
                    subtitle: mod.relativePath,
                    bytes: value,
                    isDisabled,
                  })
                }
                onFocus={() =>
                  setHoveredInfo({
                    title: mod.modName,
                    subtitle: mod.relativePath,
                    bytes: value,
                    isDisabled,
                  })
                }
                onClick={() => setSelectedMod(mod)}
                style={{
                  left: `${rect.x}%`,
                  top: `${rect.y}%`,
                  width: `${rect.w}%`,
                  height: `${rect.h}%`,
                  ...(isDisabled ? DISABLED_HATCH_STYLE : undefined),
                }}
                className={`absolute flex flex-col items-start justify-start overflow-hidden border p-1.5 text-left transition-colors focus-visible:z-20 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary ${getTileStyle(isDisabled, isLarge)} ${
                  isSelected ? 'z-10 ring-2 ring-inset ring-primary' : ''
                }`}
              >
                {showLabel && (
                  <span className="w-full truncate text-[11px] font-semibold leading-tight">
                    {mod.modName}
                  </span>
                )}
                {showSize && (
                  <span className="font-mono text-[10px] tabular-nums text-base-content/70">
                    {formatBytes(value)}
                  </span>
                )}
              </button>
            );
          })}
          {flatLayout.hiddenCount > 0 && (
            <span className="pointer-events-none absolute bottom-1.5 right-2 rounded bg-base-100/85 px-1.5 py-0.5 text-[10px] font-medium text-base-content/70">
              {t('scanner:optimizer.optimize.space.treemap_more_mods', {
                count: flatLayout.hiddenCount,
                defaultValue: '+{{count}} more smaller mods',
              })}
            </span>
          )}
        </div>
      ) : (
        <div
          className="relative h-80 w-full overflow-hidden rounded-xl border border-base-content/15 bg-base-300/35 sm:h-96"
          onMouseLeave={() => setHoveredInfo(null)}
        >
          {rootLayout.visibleGroups.map((group) => {
            const rect = rootLayout.rects.get(group.key);
            if (!rect) return null;
            const nestedLayout = nestedLayouts.get(group.key);
            const nestedMods = nestedLayout?.nestedMods ?? [];
            const nestedRects = nestedLayout?.rects ?? new Map<string, LayoutRect>();
            const showHeader = rect.w >= 14 && rect.h >= 16;
            const showNested = rect.w >= 18 && rect.h >= 24 && nestedMods.length > 0;
            const hiddenInGroup = Math.max(0, group.mods.length - nestedMods.length);
            const allDisabled = group.disabledCount === group.mods.length;
            return (
              <div
                key={group.key}
                style={{
                  left: `${rect.x}%`,
                  top: `${rect.y}%`,
                  width: `${rect.w}%`,
                  height: `${rect.h}%`,
                }}
                className="absolute p-[2px]"
              >
                <button
                  type="button"
                  aria-label={`${group.label}, ${group.mods.length} mods, ${formatBytes(group.value)}`}
                  onMouseEnter={() =>
                    setHoveredInfo({
                      title: group.label,
                      subtitle: `${group.mods.length} mods`,
                      bytes: group.value,
                      isDisabled: allDisabled,
                    })
                  }
                  onFocus={() =>
                    setHoveredInfo({
                      title: group.label,
                      subtitle: `${group.mods.length} mods`,
                      bytes: group.value,
                      isDisabled: allDisabled,
                    })
                  }
                  onClick={() => {
                    setActiveGroupKey(group.key);
                    setSelectedMod(group.mods.length === 1 ? group.mods[0] : null);
                  }}
                  className={`group flex h-full w-full flex-col overflow-hidden rounded-md border text-left transition-colors focus-visible:z-20 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary ${
                    allDisabled
                      ? 'border-warning/55 bg-base-100/75 hover:border-warning'
                      : 'border-base-content/20 bg-base-100/75 hover:border-primary/70'
                  }`}
                >
                  {showHeader && (
                    <div
                      className={`flex shrink-0 items-center justify-between gap-1 px-1.5 py-0.5 text-[10px] leading-tight ${
                        allDisabled ? 'bg-warning/15' : 'bg-base-200/80'
                      }`}
                    >
                      <span className="truncate font-semibold text-base-content">
                        {group.label}
                      </span>
                      <span className="shrink-0 font-mono tabular-nums text-base-content/65">
                        {formatBytes(group.value)}
                      </span>
                    </div>
                  )}
                  {showNested ? (
                    <div className="relative min-h-0 flex-1 overflow-hidden">
                      {nestedMods.map((mod) => {
                        const nr = nestedRects.get(mod.folderPath);
                        if (!nr) return null;
                        const modValue = getMetricBytes(mod, metric);
                        const isDisabled = !mod.isEnabled;
                        const isLarge = mod.totalBytes >= LARGE_MOD_BYTES;
                        const showModLabel = nr.w >= 26 && nr.h >= 24 && rect.w >= 22;
                        return (
                          <div
                            key={mod.folderPath}
                            style={{
                              left: `${nr.x}%`,
                              top: `${nr.y}%`,
                              width: `${nr.w}%`,
                              height: `${nr.h}%`,
                              ...(isDisabled ? DISABLED_HATCH_STYLE : undefined),
                            }}
                            className={`absolute overflow-hidden border p-1 ${getTileStyle(isDisabled, isLarge)}`}
                          >
                            {showModLabel && (
                              <span className="block truncate text-[10px] font-medium leading-tight text-base-content/90">
                                {mod.modName}
                              </span>
                            )}
                            {showModLabel && nr.h >= 38 && (
                              <span className="block font-mono text-[9px] tabular-nums text-base-content/65">
                                {formatBytes(modValue)}
                              </span>
                            )}
                          </div>
                        );
                      })}
                      {hiddenInGroup > 0 && rect.w >= 24 && rect.h >= 32 && (
                        <span className="pointer-events-none absolute bottom-1 right-1 rounded bg-base-100/85 px-1 text-[9px] font-medium text-base-content/70">
                          {t('scanner:optimizer.optimize.space.treemap_more', {
                            count: hiddenInGroup,
                            defaultValue: '+{{count}} more',
                          })}
                        </span>
                      )}
                    </div>
                  ) : (
                    <div
                      className={`h-full w-full ${allDisabled ? 'bg-warning/20' : 'bg-primary/15'}`}
                      style={allDisabled ? DISABLED_HATCH_STYLE : undefined}
                    />
                  )}
                </button>
              </div>
            );
          })}
          {rootLayout.hiddenCount > 0 && (
            <span className="pointer-events-none absolute bottom-1.5 right-2 rounded bg-base-100/85 px-1.5 py-0.5 text-[10px] font-medium text-base-content/70">
              {t('scanner:optimizer.optimize.space.treemap_more_groups', {
                count: rootLayout.hiddenCount,
                defaultValue: '+{{count}} more groups',
              })}
            </span>
          )}
        </div>
      )}

      {/* Selected mod detail bar */}
      {activeSelected && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/15 bg-base-200/45 px-3 py-2 text-xs">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5">
              <span className="truncate font-semibold text-base-content">
                {activeSelected.modName}
              </span>
              <span
                className={`badge badge-xs ${
                  activeSelected.isEnabled ? 'badge-ghost' : 'badge-warning badge-soft'
                }`}
              >
                {activeSelected.isEnabled ? 'Active' : 'Disabled'}
              </span>
            </div>
            <p className="truncate font-mono text-[11px] tabular-nums text-base-content/65">
              {t('scanner:optimizer.optimize.space.treemap_selected_meta', {
                total: formatBytes(activeSelected.totalBytes),
                dds: formatBytes(activeSelected.ddsBytes),
                buf: formatBytes(activeSelected.bufBytes),
                defaultValue: '{{total}} total · {{dds}} DDS · {{buf}} BUF',
              })}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              onClick={() => onOpenFolder(activeSelected.folderPath)}
            >
              <FolderOpen size={13} aria-hidden="true" />
              {t('scanner:optimizer.optimize.space.treemap_open', 'Open')}
            </button>
            <button
              type="button"
              className="btn btn-outline btn-error btn-xs gap-1"
              disabled={busyPath === activeSelected.folderPath}
              onClick={() => onRequestDelete(activeSelected)}
            >
              <Trash2 size={12} aria-hidden="true" />
              {t('common:actions.delete', 'Delete')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
