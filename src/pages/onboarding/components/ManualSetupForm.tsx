import { formatAppError } from '../../../shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useForm, useWatch } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';
import { z } from 'zod';
import { commands } from '../../../shared/api/tauri/bindings';
import { open } from '@tauri-apps/plugin-dialog';
import { ArrowLeft, FolderOpen, Loader2, AlertCircle } from 'lucide-react';
import type { GameConfig } from '@/entities/game';
import { GAME_OPTIONS, GameType } from '@/entities/game';
import {
  GameExecutableField,
  XxmiInstallCard,
  useGameExecutableDiscovery,
  validateSelectedGameExecutables,
} from '@/features/game-executable-detection';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';

interface ManualSetupFormProps {
  onBack: () => void;
  onSuccess: (game: GameConfig, selectedExecutable?: string) => void;
}

type FormData = {
  gameType: string;
  path: string;
};

const GAME_TYPES: Record<(typeof GAME_OPTIONS)[number]['value'], GameType> = {
  GIMI: GameType.GIMI,
  SRMI: GameType.SRMI,
  ZZMI: GameType.ZZMI,
  WWMI: GameType.WWMI,
  EFMI: GameType.EFMI,
  HIMI: GameType.HIMI,
};

function numericGameType(value: string): GameType | undefined {
  const option = GAME_OPTIONS.find((entry) => entry.value === value);
  return option ? GAME_TYPES[option.value] : undefined;
}

export function ManualSetupForm({ onBack, onSuccess }: ManualSetupFormProps) {
  const { t } = useTranslation(['onboarding', 'settings']);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [serverError, setServerError] = useState<string | null>(null);
  const [executables, setExecutables] = useState<
    Record<string, { value: string; detected: boolean }>
  >({});
  const [launchMode, setLaunchMode] = useState<'standalone' | 'xxmi_managed'>('standalone');
  const [xxmiLauncherExe, setXxmiLauncherExe] = useState('');
  const revisionRef = useRef(0);
  const submittingRef = useRef(false);

  useEffect(
    () => () => {
      revisionRef.current += 1;
    },
    [],
  );

  const {
    register,
    handleSubmit,
    setValue,
    control,
    formState: { errors },
  } = useForm<FormData>({
    resolver: zodResolver(
      z.object({
        gameType: z.string().min(1, t('manual_setup.validation.game_type_required')),
        path: z.string().min(1, t('manual_setup.validation.path_required')),
      }),
    ),
    defaultValues: { gameType: '', path: '' },
  });
  const gameType = useWatch({ control, name: 'gameType' });
  const importerPath = useWatch({ control, name: 'path' });
  const numericType = numericGameType(gameType);
  const roots = useMemo(() => (importerPath ? [importerPath] : []), [importerPath]);
  const discovery = useGameExecutableDiscovery(roots);

  const handleBrowse = async () => {
    const selectedPath = await open({
      directory: true,
      multiple: false,
      title: t('manual_setup.validation.select_folder_title'),
    });
    if (selectedPath) {
      setValue('path', selectedPath, { shouldValidate: true });
      setServerError(null);
    }
  };

  const onSubmit = async (data: FormData) => {
    if (submittingRef.current) return;
    submittingRef.current = true;
    const revision = ++revisionRef.current;
    setIsSubmitting(true);
    setServerError(null);
    if (launchMode === 'xxmi_managed' && !xxmiLauncherExe.trim()) {
      setServerError(t('settings:games.form.validation.xxmi_required'));
      submittingRef.current = false;
      setIsSubmitting(false);
      return;
    }
    discovery.cancel();
    try {
      const game = await commands.addGameManual(data.gameType, data.path);
      const executable = executables[data.gameType];
      const trimmedXxmi = xxmiLauncherExe.trim();
      const configuredGame: GameConfig = {
        ...game,
        ...(executable ? { game_exe: executable.value.trim() || null } : {}),
        ...(launchMode === 'xxmi_managed'
          ? {
              launch_mode: 'xxmi_managed' as const,
              xxmi_launcher_exe: trimmedXxmi || null,
            }
          : trimmedXxmi
            ? { xxmi_launcher_exe: trimmedXxmi }
            : {}),
      };
      if (executable?.detected) {
        await validateSelectedGameExecutables(
          [configuredGame],
          new Map([[game.id, executable.value]]),
        );
      }
      if (revision !== revisionRef.current) return;
      if (executable?.detected) onSuccess(configuredGame, executable.value);
      else onSuccess(configuredGame);
    } catch (err) {
      if (revision === revisionRef.current) setServerError(formatAppError(err));
    } finally {
      submittingRef.current = false;
      if (revision === revisionRef.current) setIsSubmitting(false);
    }
  };

  return (
    <div className="flex min-h-screen items-center justify-center bg-base-100 px-6 pt-12 pb-8">
      <WindowDragBar />
      <div className="w-full max-w-xl space-y-6">
        {/* Header */}
        <div className="flex items-start gap-3">
          <button
            onClick={() => {
              revisionRef.current += 1;
              discovery.cancel();
              onBack();
            }}
            className="btn btn-ghost btn-sm min-h-10 gap-2 px-3 whitespace-nowrap"
          >
            <ArrowLeft className="size-[18px]" />
            {t('common:actions.back')}
          </button>
          <div className="flex-1">
            <h2 className="text-xl font-medium text-base-content">{t('manual_setup.title')}</h2>
            <p className="mt-1 text-sm text-base-content/70">{t('manual_setup.subtitle')}</p>
          </div>
        </div>

        {/* Server Error */}
        {serverError && (
          <div role="alert" className="alert alert-error alert-soft text-sm">
            <AlertCircle className="size-[18px]" />
            <span>{serverError}</span>
          </div>
        )}

        {/* Form */}
        <form
          onSubmit={(event) => {
            void handleSubmit(onSubmit)(event);
          }}
          className="space-y-4"
        >
          {/* Game Type */}
          <div className="form-control w-full">
            <label className="label">
              <span className="label-text font-medium">{t('manual_setup.game_type')}</span>
            </label>
            <select
              disabled={isSubmitting}
              className={`select h-11 w-full rounded-lg ${errors.gameType ? 'select-error' : ''}`}
              aria-invalid={errors.gameType ? 'true' : 'false'}
              aria-describedby="game-type-feedback"
              {...register('gameType')}
            >
              <option value="">{t('manual_setup.game_type_placeholder')}</option>
              {GAME_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
            <div id="game-type-feedback" className="label min-h-7 py-1">
              {errors.gameType && (
                <span className="label-text-alt text-error">{errors.gameType.message}</span>
              )}
            </div>
          </div>

          {/* Path */}
          <div className="form-control w-full">
            <label className="label">
              <span className="label-text font-medium">{t('manual_setup.game_folder')}</span>
            </label>
            <div className="flex flex-col gap-2 sm:flex-row">
              <input
                type="text"
                className={`input h-11 min-w-0 flex-1 truncate rounded-lg ${errors.path ? 'input-error' : ''}`}
                placeholder={t('manual_setup.game_folder_placeholder')}
                readOnly
                aria-invalid={errors.path ? 'true' : 'false'}
                aria-describedby="game-folder-feedback"
                {...register('path')}
                value={formatWindowsPath(importerPath ?? '')}
              />
              <button
                type="button"
                disabled={isSubmitting}
                className="btn btn-neutral min-h-11 shrink-0 gap-2 whitespace-nowrap shadow-none"
                onClick={handleBrowse}
              >
                <FolderOpen className="size-4" />
                {t('manual_setup.browse')}
              </button>
            </div>
            <div id="game-folder-feedback" className="label min-h-7 py-1">
              {errors.path ? (
                <span className="label-text-alt text-error">{errors.path.message}</span>
              ) : (
                <span className="label-text-alt block w-full whitespace-normal break-words text-base-content/70">
                  {t('manual_setup.hint')}
                </span>
              )}
            </div>
          </div>

          {numericType !== undefined && (
            <GameExecutableField
              key={gameType}
              gameType={numericType}
              value={executables[gameType]?.value ?? ''}
              inputId="manual-game-executable"
              xxmiRoots={roots}
              discovery={discovery}
              disabled={isSubmitting}
              onChange={(value, detected) => {
                setExecutables((current) => ({ ...current, [gameType]: { value, detected } }));
                setServerError(null);
              }}
              onCandidateSelected={(candidate) => {
                if (!xxmiLauncherExe.trim() && candidate.xxmi_launcher_exe) {
                  setXxmiLauncherExe(formatWindowsPath(candidate.xxmi_launcher_exe));
                }
              }}
            />
          )}
          <div className="form-control w-full space-y-2">
            <label className="label py-0">
              <span className="label-text text-sm font-medium">
                {t('settings:games.form.launch_mode_label', 'Launch mode')}
              </span>
            </label>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                disabled={isSubmitting}
                className={`btn btn-sm ${
                  launchMode === 'standalone' ? 'btn-primary' : 'btn-outline border-base-content/15'
                }`}
                onClick={() => {
                  setLaunchMode('standalone');
                  setServerError(null);
                }}
              >
                {t('settings:games.form.launch_mode_standalone', 'Standalone')}
              </button>
              <button
                type="button"
                disabled={isSubmitting}
                className={`btn btn-sm ${
                  launchMode === 'xxmi_managed'
                    ? 'btn-primary'
                    : 'btn-outline border-base-content/15'
                }`}
                onClick={() => {
                  setLaunchMode('xxmi_managed');
                  setServerError(null);
                }}
              >
                {t('settings:games.form.launch_mode_xxmi', 'XXMI Managed')}
              </button>
            </div>
            {launchMode === 'xxmi_managed' && (
              <div className="join w-full">
                <input
                  type="text"
                  className="input input-bordered input-sm join-item w-full font-mono"
                  placeholder={t('settings:games.form.xxmi_placeholder')}
                  value={formatWindowsPath(xxmiLauncherExe)}
                  disabled={isSubmitting}
                  onChange={(event) => {
                    setXxmiLauncherExe(event.target.value);
                    setServerError(null);
                  }}
                />
                <button
                  type="button"
                  disabled={isSubmitting}
                  className="btn btn-neutral btn-sm join-item"
                  onClick={() => {
                    void open({
                      directory: false,
                      multiple: false,
                      title: t('settings:games.form.validation.pick_exe_title'),
                      filters: [
                        {
                          name: t('settings:games.executable_detection.file_filter'),
                          extensions: ['exe'],
                        },
                      ],
                    })
                      .then((selected) => {
                        if (typeof selected === 'string') {
                          setXxmiLauncherExe(formatWindowsPath(selected));
                          setServerError(null);
                        }
                      })
                      .catch((err) => setServerError(formatAppError(err)));
                  }}
                >
                  {t('settings:games.form.browse')}
                </button>
              </div>
            )}
          </div>
          <p className="text-sm text-base-content/70">
            {t('settings:games.executable_detection.setup_later')}
          </p>

          <XxmiInstallCard
            onInstalled={(launcherExe) => {
              if (launcherExe) {
                setXxmiLauncherExe(formatWindowsPath(launcherExe));
                setLaunchMode('xxmi_managed');
              }
              void discovery.scan(numericType !== undefined ? [numericType] : []);
            }}
          />

          {/* Actions */}
          <button
            type="submit"
            className="btn btn-primary btn-block min-h-11 gap-2 whitespace-nowrap shadow-none"
            disabled={isSubmitting}
          >
            {isSubmitting && (
              <Loader2 className="size-[18px] animate-spin motion-reduce:animate-none" />
            )}
            {t('manual_setup.submit_button')}
          </button>
        </form>
      </div>
    </div>
  );
}
