import { LoaderCircle, Play } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { launchConfiguredGame, requiresGameExecutable, type GameConfig } from '@/entities/game';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

interface DashboardQuickPlayProps {
  activeGame: GameConfig | null;
  onSetupExecutable: () => void;
}

export function DashboardQuickPlay({ activeGame, onSetupExecutable }: DashboardQuickPlayProps) {
  const { t } = useTranslation('dashboard');
  const autoCloseLauncher = useAppStore((state) => state.autoCloseLauncher);
  const [isLaunching, setIsLaunching] = useState(false);

  const handleQuickPlay = async () => {
    if (!activeGame) return;
    if (requiresGameExecutable(activeGame)) {
      onSetupExecutable();
      return;
    }

    setIsLaunching(true);
    try {
      await launchConfiguredGame(activeGame.id, autoCloseLauncher);
    } catch (cause) {
      toast.error(formatAppError(cause));
    } finally {
      setIsLaunching(false);
    }
  };

  return (
    <button
      type="button"
      className="btn btn-ghost btn-sm min-h-9 gap-2 px-3 text-base-content/65 hover:text-base-content"
      aria-label={t('actions.play_games')}
      title={t('actions.play_games')}
      disabled={!activeGame || isLaunching}
      onClick={() => void handleQuickPlay()}
    >
      {isLaunching ? (
        <LoaderCircle size={17} className="animate-spin motion-reduce:animate-none" />
      ) : (
        <Play size={17} />
      )}
      <span className="text-xs font-medium">{t('actions.play_games')}</span>
    </button>
  );
}
