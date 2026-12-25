import { useState } from 'react';
import { ChevronLeft, ChevronRight, Box, Clock } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { GameConfig } from '@/entities/game';
import type { DashboardPayload } from '../model/dashboard';
import type { ActiveKeyBinding } from '@/entities/settings';
import type { KeyViewerRuntimeDiagnostics } from '@/shared/api/tauri/bindings.gen';
import { ModThumbnail } from '@/entities/mod';
import { formatRelativeDate } from '../../../shared/lib/utils/formatters';
import { ActiveKeybindingsCard } from './ActiveKeybindingsCard';

interface DashboardActivityProps {
  activeGame: GameConfig | null;
  keybindings: ActiveKeyBinding[];
  keybindingsLoading: boolean;
  keybindingsError?: boolean;
  keyviewerRuntime?: KeyViewerRuntimeDiagnostics;
  recentMods: DashboardPayload['recent_mods'];
  objectModCounts: DashboardPayload['object_mod_counts'];
}

export function DashboardActivity({
  activeGame,
  keybindings,
  keybindingsLoading,
  keybindingsError = false,
  keyviewerRuntime,
  recentMods,
  objectModCounts,
}: DashboardActivityProps) {
  return (
    <>
      <div className="grid min-w-0 grid-cols-1 gap-4 xl:grid-cols-2 xl:gap-6">
        <ObjectModCountsCard
          key={`objects:${activeGame?.id ?? 'no-game'}`}
          gameId={activeGame?.id ?? ''}
          modPath={activeGame?.mod_path ?? null}
          counts={objectModCounts}
        />
        <RecentModsCard key={`recent:${activeGame?.id ?? 'no-game'}`} recentMods={recentMods} />
      </div>
      <ActiveKeybindingsCard
        keybindings={keybindings}
        isLoading={keybindingsLoading}
        isError={keybindingsError}
        keyviewerRuntime={keyviewerRuntime}
        gameId={activeGame?.id ?? ''}
      />
    </>
  );
}

const OBJECTS_PER_PAGE = 10;
const RECENT_MODS_PER_PAGE = 10;

function ObjectModCountsCard({
  gameId,
  modPath,
  counts,
}: {
  gameId: string;
  modPath: string | null;
  counts: DashboardPayload['object_mod_counts'];
}) {
  const { t } = useTranslation(['dashboard']);
  const [page, setPage] = useState(0);
  const pageCount = Math.max(1, Math.ceil(counts.length / OBJECTS_PER_PAGE));
  const pageIndex = Math.min(page, pageCount - 1);
  const visibleCounts = counts.slice(
    pageIndex * OBJECTS_PER_PAGE,
    (pageIndex + 1) * OBJECTS_PER_PAGE,
  );

  return (
    <section className="flex h-full min-w-0 flex-col rounded-xl border border-base-content/10 bg-base-200/60 p-5 sm:p-6">
      <h2 className="text-sm font-semibold text-base-content/75">{t('stats.top_objects')}</h2>
      {counts.length > 0 ? (
        <>
          <ol className="mt-4 flex flex-1 flex-col divide-y divide-base-content/5">
            {visibleCounts.map(({ object_name, thumbnail_path, folder_path, count }, index) => (
              <li
                key={`${object_name}:${folder_path ?? index}`}
                className="flex min-h-[4.5rem] flex-1 items-center gap-4 py-3 text-sm transition-colors hover:bg-base-300/30"
              >
                <span className="w-7 shrink-0 text-xs tabular-nums text-base-content/40">
                  {(pageIndex * OBJECTS_PER_PAGE + index + 1).toString().padStart(2, '0')}
                </span>
                <ObjectAvatar
                  key={`${object_name}:${folder_path ?? ''}:${thumbnail_path ?? ''}`}
                  gameId={gameId}
                  modPath={modPath}
                  folderPath={folder_path}
                  thumbnailPath={thumbnail_path}
                />
                <span className="min-w-0 flex-1 truncate text-base-content/80">{object_name}</span>
                <span className="shrink-0 font-semibold tabular-nums">
                  {count.toLocaleString()}
                </span>
              </li>
            ))}
          </ol>
          <DashboardPagination pageIndex={pageIndex} pageCount={pageCount} onPageChange={setPage} />
        </>
      ) : (
        <p className="mt-4 py-4 text-sm text-base-content/45">{t('charts.no_mod_data')}</p>
      )}
    </section>
  );
}

function RecentModsCard({ recentMods }: { recentMods: DashboardPayload['recent_mods'] }) {
  const { t } = useTranslation(['dashboard', 'common']);
  const [page, setPage] = useState(0);
  const pageCount = Math.max(1, Math.ceil(recentMods.length / RECENT_MODS_PER_PAGE));
  const pageIndex = Math.min(page, pageCount - 1);
  const visibleRecentMods = recentMods.slice(
    pageIndex * RECENT_MODS_PER_PAGE,
    (pageIndex + 1) * RECENT_MODS_PER_PAGE,
  );

  return (
    <section className="flex h-full min-w-0 flex-col rounded-xl border border-base-content/10 bg-base-200/60 p-5 sm:p-6">
      <h2 className="flex items-center gap-2 text-sm font-semibold text-base-content/75">
        <Clock size={16} />
        {t('activity.recent_title')}
      </h2>
      {recentMods.length > 0 ? (
        <>
          <ul className="mt-4 flex flex-1 flex-col divide-y divide-base-content/5">
            {visibleRecentMods.map((mod) => (
              <li
                key={mod.id}
                className="flex min-h-[4.5rem] flex-1 items-center justify-between gap-3 py-3 transition-colors hover:bg-base-300/30"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <ModThumbnail
                    gameId={mod.game_id}
                    folderPath={mod.folder_path}
                    sizeClassName="size-10"
                  />
                  <div className="min-w-0">
                    <p className="text-sm font-medium truncate">{mod.name}</p>
                    <p className="text-xs text-base-content/50">
                      {mod.object_name
                        ? t('activity.category', { category: mod.object_name })
                        : t('activity.uncategorized')}
                    </p>
                  </div>
                </div>
                <span className="text-xs text-base-content/40 whitespace-nowrap ml-3">
                  {formatRelativeDate(mod.indexed_at, t)}
                </span>
              </li>
            ))}
          </ul>
          <DashboardPagination pageIndex={pageIndex} pageCount={pageCount} onPageChange={setPage} />
        </>
      ) : (
        <p className="mt-4 py-4 text-center text-sm text-base-content/45">
          {t('activity.no_mods')}
        </p>
      )}
    </section>
  );
}

function DashboardPagination({
  pageIndex,
  pageCount,
  onPageChange,
}: {
  pageIndex: number;
  pageCount: number;
  onPageChange: (page: number) => void;
}) {
  const { t } = useTranslation(['dashboard']);
  if (pageCount <= 1) return null;

  return (
    <div className="mt-auto flex items-center justify-between border-t border-base-content/5 pt-4">
      <span className="text-xs tabular-nums text-base-content/55">
        {t('activity.pagination', { current: pageIndex + 1, total: pageCount })}
      </span>
      <div className="flex items-center gap-1">
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square"
          aria-label={t('activity.previous_page')}
          disabled={pageIndex === 0}
          onClick={() => onPageChange(pageIndex - 1)}
        >
          <ChevronLeft size={16} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square"
          aria-label={t('activity.next_page')}
          disabled={pageIndex + 1 >= pageCount}
          onClick={() => onPageChange(pageIndex + 1)}
        >
          <ChevronRight size={16} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}

function ObjectAvatar({
  gameId,
  modPath,
  folderPath,
  thumbnailPath,
}: {
  gameId: string;
  modPath: string | null;
  folderPath: string | null;
  thumbnailPath: string | null;
}) {
  const absFolderPath = gameId && modPath && folderPath ? `${modPath}/${folderPath}` : null;
  return (
    <ModThumbnail
      gameId={gameId}
      folderPath={absFolderPath}
      thumbnailSrc={thumbnailPath}
      sizeClassName="size-10"
      fallbackIcon={<Box size={18} aria-hidden="true" className="text-base-content/30" />}
    />
  );
}
