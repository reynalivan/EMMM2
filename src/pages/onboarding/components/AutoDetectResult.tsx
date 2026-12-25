import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { motion } from 'motion/react';
import { ArrowLeft, Trash2, AlertTriangle, Plus, Check } from 'lucide-react';
import { getGameTypeKey as getGameKey, type GameConfig } from '@/entities/game';
import type { GameExecutableCandidate } from '@/shared/api/tauri/bindings';
import {
  GameExecutableField,
  XxmiInstallCard,
  useGameExecutableDiscovery,
  validateSelectedGameExecutables,
} from '@/features/game-executable-detection';
import { formatAppError } from '@/shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';

interface AutoDetectResultProps {
  games: GameConfig[];
  xxmiRoot?: string;
  externalError?: string | null;
  onBack: () => void;
  onAddMore: () => void;
  onConfirm: (games: GameConfig[]) => void | Promise<void>;
  onRemoveGame: (gameId: string) => void;
  selectedExecutables?: ReadonlyMap<string, string>;
  onDraftChange?: (games: GameConfig[], selected: ReadonlyMap<string, string>) => void;
}

export function AutoDetectResult({
  games,
  xxmiRoot,
  externalError = null,
  onBack,
  onAddMore,
  onConfirm,
  onRemoveGame,
  selectedExecutables,
  onDraftChange,
}: AutoDetectResultProps) {
  const { t } = useTranslation('onboarding');
  const [confirmedGames, setConfirmedGames] = useState<GameConfig[]>(games);
  const [selectedPaths, setSelectedPaths] = useState(() => new Map(selectedExecutables));
  const [isConfirming, setIsConfirming] = useState(false);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const confirmationRef = useRef(0);
  const confirmingRef = useRef(false);
  const autoAppliedGameIds = useRef(new Set<string>());
  const pendingCandidateByGame = useRef(new Map<string, GameExecutableCandidate>());
  const [lookup] = useState(() => ({
    roots: [
      ...new Set(
        [xxmiRoot, ...games.flatMap((game) => [game.instance_path, game.xxmi_launcher_exe])]
          .filter((root): root is string => Boolean(root))
          .map(formatWindowsPath),
      ),
    ],
    types: [
      ...new Set(games.filter((game) => !game.game_exe?.trim()).map((game) => game.game_type)),
    ],
  }));
  const discovery = useGameExecutableDiscovery(lookup.roots);
  const { candidates, completedTypes, scan } = discovery;

  const updateDraft = useCallback(
    (next: GameConfig[], selected: Map<string, string>) => {
      setConfirmedGames(next);
      setSelectedPaths(selected);
      setConfirmError(null);
      onDraftChange?.(next, selected);
    },
    [onDraftChange],
  );

  useEffect(() => {
    if (lookup.types.length > 0) void scan(lookup.types);
  }, [scan, lookup.types]);

  useEffect(() => {
    const completedGameTypes = new Set(completedTypes);
    const candidatesByType = new Map<number, typeof candidates>();
    for (const candidate of candidates) {
      if (!completedGameTypes.has(candidate.game_type)) continue;
      candidatesByType.set(candidate.game_type, [
        ...(candidatesByType.get(candidate.game_type) ?? []),
        candidate,
      ]);
    }

    const selected = new Map(selectedPaths);
    let changed = false;
    const nextGames = confirmedGames.map((game) => {
      const candidates = candidatesByType.get(game.game_type) ?? [];
      if (game.game_exe?.trim()) {
        autoAppliedGameIds.current.add(game.id);
        return game;
      }
      if (autoAppliedGameIds.current.has(game.id) || candidates.length !== 1) return game;
      const candidate = candidates[0];
      const executable = formatWindowsPath(candidate.executable_path);
      autoAppliedGameIds.current.add(game.id);
      selected.set(game.id, executable);
      changed = true;
      return {
        ...game,
        game_exe: executable,
        mod_path:
          !game.mod_path?.trim() && candidate.suggested_mods_path
            ? formatWindowsPath(candidate.suggested_mods_path)
            : game.mod_path,
        xxmi_launcher_exe:
          !game.xxmi_launcher_exe?.trim() && candidate.xxmi_launcher_exe
            ? formatWindowsPath(candidate.xxmi_launcher_exe)
            : game.xxmi_launcher_exe,
      };
    });

    if (changed) updateDraft(nextGames, selected);
  }, [candidates, completedTypes, confirmedGames, selectedPaths, updateDraft]);

  useEffect(
    () => () => {
      confirmationRef.current += 1;
    },
    [],
  );

  const leave = (callback: () => void) => {
    confirmationRef.current += 1;
    discovery.cancel();
    callback();
  };

  const handleConfirm = async () => {
    if (confirmingRef.current) return;
    confirmingRef.current = true;
    setIsConfirming(true);
    setConfirmError(null);
    discovery.cancel();
    const revision = ++confirmationRef.current;
    try {
      await validateSelectedGameExecutables(confirmedGames, selectedPaths);
      if (revision !== confirmationRef.current) return;
      await onConfirm(confirmedGames);
    } catch (error) {
      if (revision === confirmationRef.current) setConfirmError(formatAppError(error));
    } finally {
      confirmingRef.current = false;
      if (revision === confirmationRef.current) setIsConfirming(false);
    }
  };

  const handleRemove = (gameId: string) => {
    const selected = new Map(selectedPaths);
    selected.delete(gameId);
    updateDraft(
      confirmedGames.filter((g) => g.id !== gameId),
      selected,
    );
    onRemoveGame(gameId);
  };

  const getGameTypeKey = (type?: string | number) => {
    if (type === undefined || type === null) return '';
    const typeStr = String(type);
    const translationKey = `manual_setup.game_types.${typeStr.toLowerCase()}`;
    const translatedValue = t(translationKey);
    return translatedValue === translationKey ? typeStr : translatedValue;
  };

  return (
    <div className="relative flex min-h-screen flex-col items-center bg-base-100 px-6 pt-12 pb-8">
      <WindowDragBar />
      <div className="mb-6 flex w-full max-w-3xl items-center">
        <button
          onClick={() => leave(onBack)}
          className="btn btn-ghost btn-sm gap-2"
          aria-label={t('result.back')}
        >
          <ArrowLeft className="w-4 h-4" />
          {t('result.back_to_welcome')}
        </button>
      </div>

      <motion.div
        initial={{ opacity: 0, y: 6 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.2 }}
        className="mb-6 flex w-full max-w-3xl items-start gap-3"
      >
        <Check size={18} className="mt-1 shrink-0 text-success" aria-hidden="true" />
        <div>
          <h2 className="text-2xl font-medium text-base-content">
            {t('result.title', { count: confirmedGames.length })}
          </h2>
          <p className="mt-1 text-sm text-base-content/70">{t('result.subtitle')}</p>
        </div>
      </motion.div>

      {(externalError || confirmError) && (
        <div role="alert" className="alert alert-error mb-4 w-full max-w-3xl">
          {externalError || confirmError}
        </div>
      )}

      <div className="max-h-[55vh] w-full max-w-3xl overflow-y-auto rounded-xl border border-base-content/10 bg-base-200/50 p-4 sm:p-5">
        <div className="space-y-3">
          {confirmedGames.map((game) => (
            <motion.div
              layout
              key={game.id}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              className="flex flex-col gap-2 rounded-lg border border-base-content/10 bg-base-100 p-3"
            >
              <div className="flex items-center justify-between gap-4">
                <div className="flex-1 min-w-0">
                  <h3 className="truncate text-base font-medium text-base-content">{game.name}</h3>
                  <code className="mt-1 block truncate font-mono text-xs text-base-content/65">
                    {formatWindowsPath(game.instance_path || game.mod_path)}
                  </code>
                </div>
                <div className="flex items-center gap-2">
                  <span className="badge badge-outline badge-sm px-2 font-medium">
                    {getGameTypeKey(getGameKey(game.game_type))}
                  </span>
                  <button
                    className="btn btn-ghost btn-sm btn-square text-error hover:bg-error/10"
                    onClick={() => handleRemove(game.id)}
                    title={t('result.remove_tip')}
                    aria-label={t('result.remove_tip')}
                    disabled={isConfirming}
                  >
                    <Trash2 className="size-4" />
                  </button>
                </div>
              </div>

              {game.launch_mode === 'xxmi_managed' && (
                <div className="text-xs text-success">{t('result.managed_by_xxmi')}</div>
              )}

              <GameExecutableField
                gameType={game.game_type}
                value={game.game_exe ?? ''}
                inputId={`onboarding-executable-${game.id}`}
                discovery={discovery}
                xxmiRoots={lookup.roots}
                disabled={isConfirming}
                compact
                hideResultsWhenValueSet
                onCandidateSelected={(candidate) => {
                  pendingCandidateByGame.current.set(game.id, candidate);
                }}
                onChange={(value, detected) => {
                  autoAppliedGameIds.current.add(game.id);
                  const candidate = detected
                    ? pendingCandidateByGame.current.get(game.id)
                    : undefined;
                  pendingCandidateByGame.current.delete(game.id);
                  const path = formatWindowsPath(value);
                  const selected = new Map(selectedPaths);
                  if (detected) selected.set(game.id, path);
                  else selected.delete(game.id);
                  updateDraft(
                    confirmedGames.map((entry) =>
                      entry.id === game.id
                        ? {
                            ...entry,
                            game_exe: path.trim() || null,
                            mod_path:
                              !entry.mod_path?.trim() && candidate?.suggested_mods_path
                                ? formatWindowsPath(candidate.suggested_mods_path)
                                : entry.mod_path,
                            xxmi_launcher_exe:
                              !entry.xxmi_launcher_exe?.trim() && candidate?.xxmi_launcher_exe
                                ? formatWindowsPath(candidate.xxmi_launcher_exe)
                                : entry.xxmi_launcher_exe,
                          }
                        : entry,
                    ),
                    selected,
                  );
                }}
              />

              {game.warnings && game.warnings.length > 0 && (
                <div className="mt-1 border-t border-base-content/10 pt-3">
                  <h3 className="mb-2 flex items-center gap-2 text-sm font-medium text-warning">
                    <AlertTriangle className="size-4" />
                    {t('result.warnings_header')}
                  </h3>
                  <ul className="space-y-1 text-sm text-base-content/70">
                    {game.warnings.map((w: string, i: number) => (
                      <li key={i} className="flex items-start gap-2">
                        <span className="mt-2 size-1 shrink-0 rounded-full bg-base-content/40" />
                        {w}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </motion.div>
          ))}
        </div>
      </div>

      {confirmedGames.some((g) => !g.xxmi_launcher_exe?.trim()) && (
        <XxmiInstallCard
          className="mt-4 w-full max-w-3xl"
          onInstalled={(launcherExe) => {
            const normalized = formatWindowsPath(launcherExe);
            updateDraft(
              confirmedGames.map((entry) =>
                entry.xxmi_launcher_exe?.trim()
                  ? entry
                  : {
                      ...entry,
                      xxmi_launcher_exe: normalized,
                      launch_mode: entry.loader_exe?.trim() ? entry.launch_mode : 'xxmi_managed',
                    },
              ),
              selectedPaths,
            );
          }}
        />
      )}

      <div className="mt-6 flex w-full max-w-3xl flex-col-reverse gap-3 sm:flex-row sm:justify-between">
        <button className="btn btn-outline min-h-11 gap-2" onClick={() => leave(onAddMore)}>
          <Plus className="size-4" />
          {t('result.add_another')}
        </button>
        <button
          className="btn btn-primary min-h-11 flex-1 gap-2 px-6 shadow-none transition-colors duration-150 sm:flex-initial sm:min-w-48"
          disabled={isConfirming || confirmedGames.length === 0}
          onClick={() => {
            void handleConfirm();
          }}
        >
          {t('result.confirm')}
          <Check className="size-4" />
        </button>
      </div>
    </div>
  );
}
