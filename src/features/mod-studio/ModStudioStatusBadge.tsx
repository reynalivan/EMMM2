import { useQuery } from '@tanstack/react-query';
import { Sparkles } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatActiveStudioParts } from './components/studioConstants';
import { openModStudioModal } from './store';

interface ModStudioStatusBadgeProps {
  gameId: string | null;
  gameType: number | null;
  folderPath: string;
  folderName: string;
  enabled: boolean;
  prominent?: boolean;
}

export function ModStudioStatusBadge({
  gameId,
  gameType,
  folderPath,
  folderName,
  enabled,
  prominent = false,
}: ModStudioStatusBadgeProps) {
  const { t } = useTranslation('common');
  const supported = gameType === 0 || gameType === 1 || gameType === 3 || gameType === 5;

  const { data: activeState } = useQuery({
    queryKey: ['glossy-skin-status', gameId, folderPath],
    queryFn: () => commands.glossySkinStatus(gameId!, folderPath),
    enabled: Boolean(enabled && gameId && folderPath && supported),
    staleTime: 60_000,
    retry: false,
  });

  const { data: bodyShapeState } = useQuery({
    queryKey: ['body-shape-status', gameId, folderPath],
    queryFn: () =>
      typeof commands.bodyShapeStatus === 'function'
        ? commands.bodyShapeStatus(gameId!, folderPath)
        : Promise.resolve(null),
    enabled: Boolean(enabled && gameId && folderPath && supported),
    staleTime: 60_000,
    retry: false,
  });

  if (!enabled || !gameId || !folderPath || !supported) {
    return null;
  }

  const hasActiveBodyShape = Boolean(
    bodyShapeState &&
    (bodyShapeState.chest !== 0 ||
      bodyShapeState.waist_belly !== 0 ||
      bodyShapeState.hips !== 0 ||
      bodyShapeState.thighs !== 0),
  );
  const parts = formatActiveStudioParts(activeState, hasActiveBodyShape, t);
  const hasActive = parts.length > 0;

  return (
    <div className={prominent ? 'space-y-1.5' : undefined}>
      <button
        type="button"
        className={
          prominent
            ? `btn btn-sm btn-primary h-9 min-h-9 w-full justify-center gap-2 border-0 font-semibold text-white hover:brightness-110`
            : `btn btn-xs h-6 min-h-6 max-w-full gap-1.5 px-2.5 text-[11px] font-medium ${
                hasActive
                  ? 'btn-primary btn-outline'
                  : 'btn-ghost border border-base-content/15 text-base-content/80 hover:border-primary/40 hover:bg-primary/10 hover:text-primary'
              }`
        }
        title={t('glossy_skin.title')}
        onClick={() => openModStudioModal({ gameId, folderPath, folderName })}
      >
        <Sparkles size={prominent ? 14 : 12} className="shrink-0" aria-hidden="true" />
        <span className="truncate">{t('glossy_skin.title')}</span>
        {!prominent && hasActive && (
          <span className="badge badge-primary badge-xs shrink-0 font-normal">
            {parts.join(' · ')}
          </span>
        )}
      </button>
      {prominent && hasActive && (
        <div
          className="flex flex-wrap items-center justify-center gap-1"
          data-testid="mod-studio-active-parts"
        >
          {parts.map((part) => (
            <span
              key={part}
              className="badge badge-ghost badge-xs border-base-content/10 bg-base-200/60 font-normal text-base-content/75"
            >
              {part}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
