import { ExternalLink, Gamepad2, LocateFixed } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export interface OverlayQuickPickerGame {
  id: string;
  name: string;
}

interface OverlayQuickPickerProps {
  games: OverlayQuickPickerGame[];
  activeGameId: string | null;
  busy: boolean;
  onSelectGame: (gameId: string) => void;
  onOpenMainWindow: () => void;
  onResetPosition: () => void;
}

export function OverlayQuickPicker({
  games,
  activeGameId,
  busy,
  onSelectGame,
  onOpenMainWindow,
  onResetPosition,
}: OverlayQuickPickerProps) {
  const { t } = useTranslation(['settings', 'common']);

  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-4 p-6">
      <div className="text-center">
        <div className="mx-auto mb-2 flex h-10 w-10 items-center justify-center rounded-xl bg-primary/15 text-primary">
          <Gamepad2 size={20} />
        </div>
        <h2 className="text-sm font-semibold">
          {t('settings:overlay_gamepad.picker.title', 'Select a Game')}
        </h2>
        <p className="mt-0.5 text-xs text-base-content/60">
          {t(
            'settings:overlay_gamepad.picker.subtitle',
            'No target game is focused in the foreground.',
          )}
        </p>
      </div>

      <div className="grid w-full max-w-md grid-cols-1 gap-1.5 sm:grid-cols-2">
        {games.map((game) => {
          const isCurrent = game.id === activeGameId;
          return (
            <button
              key={game.id}
              type="button"
              disabled={busy}
              onClick={() => onSelectGame(game.id)}
              className={`btn btn-sm justify-start truncate ${
                isCurrent ? 'btn-primary' : 'btn-outline border-base-content/15'
              }`}
            >
              <span className="truncate">{game.name}</span>
            </button>
          );
        })}
      </div>

      <div className="flex items-center gap-2 pt-2">
        <button
          type="button"
          disabled={busy}
          onClick={onOpenMainWindow}
          className="btn btn-ghost btn-xs gap-1.5"
        >
          <ExternalLink size={12} />
          {t('settings:overlay_gamepad.picker.open_main', 'Open EMMM')}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={onResetPosition}
          className="btn btn-ghost btn-xs gap-1.5"
        >
          <LocateFixed size={12} />
          {t('settings:overlay_gamepad.picker.reset_position', 'Reset Position')}
        </button>
      </div>
    </div>
  );
}
