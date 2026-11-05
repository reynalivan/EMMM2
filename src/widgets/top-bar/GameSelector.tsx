import { ChevronDown, Gamepad2, Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { GAME_OPTIONS, useActiveGame, type GameConfig } from '@/entities/game';
import { useGameSwitch } from '@/features/workspace-runtime';
import { useAppStore } from '@/app/store';
import { LiquidSurface } from '@/shared/ui/liquid';

interface GameSelectorProps {
  compact?: boolean;
}

export default function GameSelector({ compact = false }: GameSelectorProps) {
  const { t } = useTranslation('layout');
  const { activeGame, games = [], isLoading } = useActiveGame();
  const requestedGameId = useAppStore((state) => state.requestedGameId);
  const activeActivation = useAppStore((state) =>
    activeGame?.id ? state.gameActivationByGame[activeGame.id] : undefined,
  );
  const { switchGame } = useGameSwitch();
  const selectedGameId = requestedGameId ?? activeGame?.id;
  const selectedGame = games.find((game) => game.id === selectedGameId) ?? activeGame;
  const activeLabel = selectedGame?.name ?? t('game_selector.select_game');
  const activeShort =
    GAME_OPTIONS.find((option) => option.value === String(selectedGame?.game_type))
      ?.label.split(' (')[0]
      .split(' ')
      .map((word: string) => word[0])
      .join('') ?? '-';

  const handleGameSelection = (game: GameConfig) => {
    if (requestedGameId === game.id) return;
    const retryingActive =
      game.id === activeGame?.id &&
      (activeActivation?.phase === 'failed' || activeActivation?.phase === 'source_unavailable');
    if (game.id === activeGame?.id && requestedGameId === null && !retryingActive) return;
    void switchGame(game.id).catch((error: unknown) => {
      console.error('Failed to activate selected game', error);
    });
  };

  if (isLoading) {
    if (compact) {
      return (
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square"
          disabled
          aria-label={t('game_selector.loading')}
        >
          <span className="loading loading-spinner loading-xs text-primary" />
        </button>
      );
    }
    return (
      <div className="flex min-w-36 items-center px-2 py-1">
        <div className="flex min-w-0 flex-col">
          <span className="text-sm font-semibold leading-none text-base-content">
            {t('app.name')}
          </span>
          <span className="mt-0.5 flex items-center gap-1 text-[10px] text-base-content/55">
            <span className="loading loading-spinner loading-xs text-primary" />
            {t('game_selector.loading')}
          </span>
        </div>
      </div>
    );
  }

  if (games.length === 0) {
    if (compact) {
      return (
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square"
          disabled
          aria-label={t('game_selector.add_game')}
        >
          <Plus size={16} aria-hidden="true" />
        </button>
      );
    }
    return (
      <div className="flex min-w-36 items-center px-2 py-1">
        <div className="flex min-w-0 flex-col">
          <span className="text-sm font-semibold leading-none text-base-content">
            {t('app.name')}
          </span>
          <span className="mt-0.5 flex items-center gap-1 text-[10px] text-warning/80">
            <Plus size={12} aria-hidden="true" />
            {t('game_selector.add_game')}
          </span>
        </div>
      </div>
    );
  }

  return (
    <div className="dropdown dropdown-bottom">
      <button
        type="button"
        className={
          compact
            ? 'btn btn-ghost btn-sm btn-square text-base-content/75 hover:text-base-content'
            : 'group flex min-w-36 max-w-52 cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-left text-base-content/75 transition-[background-color,color] duration-150 hover:bg-base-content/5 hover:text-base-content md:px-3'
        }
        aria-label={t('game_selector.select_game')}
      >
        <Gamepad2
          size={15}
          className="shrink-0 text-base-content/45 transition-colors group-hover:text-primary"
        />
        {!compact && (
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="text-sm font-semibold leading-none text-base-content">
              {t('app.name')}
            </span>
            <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[10px] font-medium text-base-content/55 group-hover:text-base-content/75">
              <span className="hidden truncate sm:inline">{activeLabel}</span>
              <span className="sm:hidden">{activeShort}</span>
              <span className="hidden shrink-0 text-base-content/40 lg:inline">
                {t('game_selector.configured_count', { count: games.length })}
              </span>
            </span>
          </span>
        )}
        {!compact && (
          <ChevronDown
            size={13}
            className="text-base-content/45 transition-colors group-hover:text-base-content/70"
            aria-hidden="true"
          />
        )}
      </button>
      <LiquidSurface
        liquidRole="overlay"
        className="dropdown-content z-[var(--workspace-layer-popover)] mt-2 w-56 rounded-box shadow-sm"
      >
        <ul tabIndex={0} className="menu w-full p-2">
          {games.map((game) => {
            const isSelected = selectedGameId === game.id;
            const canRetry =
              game.id === activeGame?.id &&
              (activeActivation?.phase === 'failed' ||
                activeActivation?.phase === 'source_unavailable');

            return (
              <li key={game.id}>
                <button
                  type="button"
                  onClick={() => handleGameSelection(game)}
                  className={`hover:bg-base-content/10 ${
                    isSelected ? 'text-primary font-bold bg-primary/10' : 'text-base-content/70'
                  }`}
                >
                  <span>{game.name}</span>
                  {canRetry && (
                    <span className="ml-auto text-xs font-medium text-warning">
                      {t('game_selector.retry')}
                    </span>
                  )}
                </button>
              </li>
            );
          })}
        </ul>
      </LiquidSurface>
    </div>
  );
}
