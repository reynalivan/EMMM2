import { useState, type ReactNode } from 'react';
import { ChevronDown, Gamepad2, Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useInRouterContext, useNavigate } from 'react-router-dom';
import { GAME_OPTIONS, useActiveGame, type GameConfig } from '@/entities/game';
import { useGameSwitch } from '@/features/workspace-runtime';
import { useAppStore } from '@/app/store';
import { formatAppError } from '@/shared/lib/appError';
import { LiquidSurface } from '@/shared/ui/liquid';
import { toast } from '@/shared/ui/toast';

interface GameSelectorProps {
  compact?: boolean;
  playControl?: ReactNode;
}

function AddGameRouteTrigger({
  compact,
  appName,
  label,
}: {
  compact: boolean;
  appName: string;
  label: string;
}) {
  const navigate = useNavigate();

  if (compact) {
    return (
      <button
        type="button"
        className="btn btn-ghost btn-sm btn-square"
        onClick={() => navigate('/welcome')}
        aria-label={label}
      >
        <Plus size={16} aria-hidden="true" />
      </button>
    );
  }

  return (
    <button
      type="button"
      className="flex min-w-36 items-center rounded-md px-2 py-1 text-left transition-colors hover:bg-base-content/5"
      onClick={() => navigate('/welcome')}
    >
      <div className="flex min-w-0 flex-col">
        <span className="text-sm font-semibold leading-none text-base-content">{appName}</span>
        <span className="mt-0.5 flex items-center gap-1 text-[10px] text-warning/80">
          <Plus size={12} aria-hidden="true" />
          {label}
        </span>
      </div>
    </button>
  );
}

export default function GameSelector({ compact = false, playControl }: GameSelectorProps) {
  const { t } = useTranslation('layout');
  const [isDropdownOpen, setIsDropdownOpen] = useState(false);
  const inRouter = useInRouterContext();
  const { activeGame, games = [], isLoading } = useActiveGame();
  const requestedGameId = useAppStore((state) => state.requestedGameId);
  const activeActivation = useAppStore((state) =>
    activeGame?.id ? state.gameActivationByGame[activeGame.id] : undefined,
  );
  const { switchGame } = useGameSwitch();
  const selectedGameId = requestedGameId ?? activeGame?.id;
  const selectedGame = games.find((game) => game.id === selectedGameId) ?? activeGame;
  const activeLabel = selectedGame?.name ?? t('game_selector.select_game');
  const matchedOption =
    typeof selectedGame?.game_type === 'number'
      ? GAME_OPTIONS[selectedGame.game_type]
      : GAME_OPTIONS.find((option) => option.value === String(selectedGame?.game_type));
  const activeShort =
    matchedOption?.label
      .split(' (')[0]
      .split(' ')
      .map((word: string) => word[0])
      .join('') ?? '-';

  const handleGameSelection = (game: GameConfig) => {
    (document.activeElement as HTMLElement | null)?.blur();
    setIsDropdownOpen(false);
    if (requestedGameId === game.id) return;
    const retryingActive =
      game.id === activeGame?.id &&
      (activeActivation?.phase === 'failed' || activeActivation?.phase === 'source_unavailable');
    if (game.id === activeGame?.id && requestedGameId === null && !retryingActive) return;
    void switchGame(game.id).catch((error: unknown) => {
      console.error('Failed to activate selected game', error);
      toast.error(formatAppError(error));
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
    if (inRouter) {
      return (
        <AddGameRouteTrigger
          compact={compact}
          appName={t('app.name')}
          label={t('game_selector.add_game')}
        />
      );
    }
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

  const menu = (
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
                  isSelected ? 'bg-primary/10 font-bold text-primary' : 'text-base-content/70'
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
  );

  const dropdownProps = {
    className: 'dropdown dropdown-bottom',
    'data-browser-overlay': isDropdownOpen ? 'true' : undefined,
    onFocus: () => setIsDropdownOpen(true),
    onBlur: (event: React.FocusEvent<HTMLDivElement>) => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
        setIsDropdownOpen(false);
      }
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        (document.activeElement as HTMLElement | null)?.blur();
        setIsDropdownOpen(false);
      }
    },
  };

  if (compact) {
    return (
      <div {...dropdownProps}>
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square h-8 min-h-8 w-8 text-base-content/75 hover:text-base-content"
          aria-label={t('game_selector.select_game')}
        >
          <Gamepad2 size={15} aria-hidden="true" />
        </button>
        {menu}
      </div>
    );
  }

  return (
    <div className="inline-flex h-8 items-center rounded-lg border border-base-content/12 bg-base-200/45 px-1">
      <div {...dropdownProps}>
        <button
          type="button"
          className="group flex h-6 max-w-64 cursor-pointer items-center gap-1.5 rounded-md px-2 text-left text-xs text-base-content/80 transition-[background-color,color] duration-150 hover:bg-base-content/6 hover:text-base-content"
          aria-label={t('game_selector.select_game')}
        >
          <Gamepad2
            size={14}
            className="shrink-0 text-base-content/50 transition-colors group-hover:text-primary"
            aria-hidden="true"
          />
          <span className="shrink-0 font-semibold text-base-content">{t('app.name')}</span>
          <span className="h-3 w-px shrink-0 bg-base-content/15" aria-hidden="true" />
          <span className="truncate font-medium text-base-content/75 group-hover:text-base-content">
            {activeLabel || activeShort}
          </span>
          <span className="hidden shrink-0 text-[11px] tabular-nums text-base-content/45 lg:inline">
            ({games.length})
          </span>
          <ChevronDown
            size={12}
            className="shrink-0 text-base-content/45 transition-colors group-hover:text-base-content/70"
            aria-hidden="true"
          />
        </button>
        {menu}
      </div>
      {playControl && (
        <>
          <span className="mx-0.5 h-3.5 w-px shrink-0 bg-base-content/15" aria-hidden="true" />
          {playControl}
        </>
      )}
    </div>
  );
}
