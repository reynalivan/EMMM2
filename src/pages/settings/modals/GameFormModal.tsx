import { useDialogSync } from '../../../shared/lib/hooks/useDialogSync';
import { useEffect, useRef, useState } from 'react';
import { useController, useForm, useWatch } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';
import { open } from '@tauri-apps/plugin-dialog';
import { X, FolderOpen, LoaderCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { GameType, type GameConfig } from '@/entities/game';
import { formatAppError } from '../../../shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import {
  GameExecutableField,
  validateSelectedGameExecutables,
} from '@/features/game-executable-detection';
import {
  buildDefaultGameFormValues,
  getGameSchema,
  toGameConfig,
  type GameFormData,
} from './gameFormSchema';
import { GameLaunchModeSection } from './GameLaunchModeSection';
import { DirectLoaderSetupWizard } from './DirectLoaderSetupWizard';
import { GamePreLaunchSection } from './GamePreLaunchSection';

interface GameFormModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: (game: GameConfig) => Promise<boolean>;
  initialData?: GameConfig | null;
  existingModPaths: string[];
  isSourceMigrationPending?: boolean;
  launchSetupMode?: 'standalone' | 'xxmi_managed' | null;
}

export default function GameFormModal(props: GameFormModalProps) {
  return (
    <GameFormSession
      key={`${props.isOpen}:${props.initialData?.id ?? 'new'}:${props.launchSetupMode ?? 'full'}`}
      {...props}
    />
  );
}

function GameFormSession({
  isOpen,
  onClose,
  onSave,
  initialData,
  existingModPaths,
  isSourceMigrationPending = false,
  launchSetupMode = null,
}: GameFormModalProps) {
  const { t } = useTranslation('settings');
  const schema = getGameSchema(t, existingModPaths, launchSetupMode);
  const {
    register,
    handleSubmit,
    setValue,
    reset,
    control,
    formState: { errors, isSubmitting, isValid },
  } = useForm<GameFormData>({
    resolver: zodResolver(schema),
    mode: 'onChange',
    defaultValues: buildDefaultGameFormValues(initialData),
  });

  const dialogRef = useRef<HTMLDialogElement>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const sessionActive = useRef(isOpen);
  const isBusy = isSubmitting || isSourceMigrationPending;
  const launchMode = useWatch({ control, name: 'launch_mode' });
  const standaloneLaunchTarget = useWatch({ control, name: 'standalone_launch_target' });
  const gameType = useWatch({ control, name: 'game_type' });
  const { field: executableField } = useController({ control, name: 'game_exe' });
  const { field: modPathField } = useController({ control, name: 'mod_path' });
  const { field: readyToMovePathField } = useController({
    control,
    name: 'ready_to_move_path',
  });
  const { field: loaderExeField } = useController({ control, name: 'loader_exe' });
  const { field: xxmiLauncherExeField } = useController({ control, name: 'xxmi_launcher_exe' });
  const { field: officialLauncherExeField } = useController({
    control,
    name: 'official_launcher_exe',
  });
  const xxmiLauncher = useWatch({ control, name: 'xxmi_launcher_exe' });
  const preLaunchEnabled = useWatch({ control, name: 'pre_launch.enabled' }) ?? false;
  const detectedExecutable = useRef<string | null>(null);

  useEffect(() => {
    detectedExecutable.current = null;
  }, [gameType]);

  useDialogSync(dialogRef, isOpen);

  useEffect(() => {
    sessionActive.current = isOpen;
    return () => {
      sessionActive.current = false;
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    setSubmitError(null);
    reset(buildDefaultGameFormValues(initialData));
  }, [isOpen, initialData, reset]);

  const onSubmit = async (data: GameFormData) => {
    const gameConfig = toGameConfig(data);
    const initialExe = initialData?.game_exe?.trim() || null;
    const pathsToValidate = new Map<string, string>();
    if (
      gameConfig.game_exe &&
      (detectedExecutable.current === gameConfig.game_exe || gameConfig.game_exe !== initialExe)
    ) {
      pathsToValidate.set(gameConfig.id, gameConfig.game_exe);
    }
    setSubmitError(null);
    try {
      await validateSelectedGameExecutables([gameConfig], pathsToValidate);
      if (!sessionActive.current) return;
      const saved = await onSave(gameConfig);
      if (saved && sessionActive.current) onClose();
    } catch (error) {
      if (sessionActive.current) setSubmitError(formatAppError(error));
    }
  };

  const pickFolder = async (field: 'mod_path' | 'ready_to_move_path') => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: t(
          field === 'mod_path'
            ? 'games.form.validation.pick_folder_title'
            : 'games.form.validation.pick_ready_to_move_title',
        ),
      });
      if (sessionActive.current && selected && typeof selected === 'string') {
        setValue(field, selected, { shouldValidate: true });
      }
    } catch (err) {
      console.error(t('games.form.validation.pick_folder_error'), err);
    }
  };

  const pickExe = async (field: 'loader_exe' | 'xxmi_launcher_exe' | 'official_launcher_exe') => {
    try {
      const titleKey =
        field === 'loader_exe'
          ? 'games.form.validation.pick_loader_title'
          : field === 'official_launcher_exe'
            ? 'games.form.validation.pick_official_launcher_title'
            : 'games.form.validation.pick_xxmi_title';
      const extensions =
        field === 'official_launcher_exe' ? ['exe', 'lnk'] : ['exe', 'lnk', 'bat', 'cmd'];
      const selected = await open({
        directory: false,
        multiple: false,
        title: t(titleKey, 'Select Executable'),
        filters: [{ name: 'Launch Targets', extensions }],
      });
      if (sessionActive.current && selected && typeof selected === 'string') {
        setValue(field, selected, { shouldValidate: true });
      }
    } catch (err) {
      console.error(t('games.form.validation.pick_file_error'), err);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal"
      onCancel={(event) => {
        if (isBusy) event.preventDefault();
      }}
      onClose={() => {
        if (sessionActive.current && !isBusy) onClose();
      }}
    >
      <div
        className={`modal-box flex max-h-[calc(100dvh-1.5rem)] w-full flex-col overflow-hidden rounded-lg border border-base-content/10 bg-base-100 p-0 shadow-none ${
          launchSetupMode === 'standalone' ? 'max-w-xl' : 'max-w-lg'
        }`}
      >
        <div className="flex shrink-0 items-center justify-between border-b border-base-content/10 bg-base-200 px-5 py-4">
          <h3 className="text-base font-medium">
            {launchSetupMode === 'standalone'
              ? t('games.form.setup_direct_title', 'Set up Direct Loader')
              : launchSetupMode === 'xxmi_managed'
                ? t('games.form.setup_xxmi_title', 'Set up XXMI Launcher')
                : initialData
                  ? t('games.form.title_edit')
                  : t('games.form.title_add')}
          </h3>
          <button onClick={onClose} className="btn btn-ghost btn-sm btn-square" disabled={isBusy}>
            <X size={20} />
          </button>
        </div>

        <form
          onSubmit={(event) => void handleSubmit(onSubmit)(event)}
          className={`min-h-0 flex-1 overflow-y-auto p-6 space-y-4 ${isSourceMigrationPending ? 'pointer-events-none opacity-70' : ''}`}
        >
          {launchSetupMode === 'standalone' ? (
            <DirectLoaderSetupWizard
              gameType={gameType}
              modsPath={modPathField.value ?? ''}
              standaloneLaunchTarget={standaloneLaunchTarget ?? 'direct_exe'}
              isBusy={isBusy}
              isValid={isValid}
              submitError={submitError}
              register={register}
              errors={errors}
              setValue={setValue}
              loaderExeField={loaderExeField}
              executableField={executableField}
              officialLauncherExeField={officialLauncherExeField}
              xxmiRoots={[initialData?.instance_path ?? '', xxmiLauncher ?? '']}
              onGameExeChange={(path, detected) => {
                detectedExecutable.current = detected ? path : null;
                executableField.onChange(path);
              }}
              onPickExe={(field) => void pickExe(field)}
              onClose={onClose}
            />
          ) : (
            <>
              {launchSetupMode === 'xxmi_managed' ? (
                <p className="text-xs text-base-content/65">
                  {t(
                    'games.form.setup_xxmi_desc',
                    'Select your XXMI Launcher to enable XXMI launch.',
                  )}
                </p>
              ) : (
                <>
                  {/* Name & Type */}
                  <div className="grid grid-cols-2 gap-4">
                    <div className="form-control">
                      <label className="label">
                        <span className="label-text font-medium">{t('games.form.name_label')}</span>
                      </label>
                      <input
                        type="text"
                        className={`input input-bordered w-full ${errors.name ? 'input-error' : ''}`}
                        placeholder={t('games.form.name_placeholder')}
                        {...register('name')}
                      />
                      {errors.name && (
                        <span className="text-error text-xs mt-1">{errors.name.message}</span>
                      )}
                    </div>

                    <div className="form-control">
                      <label className="label">
                        <span className="label-text font-medium">{t('games.form.type_label')}</span>
                      </label>
                      <select
                        className="select select-bordered w-full"
                        {...register('game_type', { valueAsNumber: true })}
                      >
                        <option value={GameType.GIMI}>{t('games.types.gimi')}</option>
                        <option value={GameType.SRMI}>{t('games.types.srmi')}</option>
                        <option value={GameType.ZZMI}>{t('games.types.zzmi')}</option>
                        <option value={GameType.WWMI}>{t('games.types.wwmi')}</option>
                        <option value={GameType.EFMI}>{t('games.types.efmi')}</option>
                      </select>
                    </div>
                  </div>

                  <div className="form-control">
                    <label className="label">
                      <span className="label-text font-medium">
                        {t('games.form.launch_mode_label')}
                      </span>
                    </label>
                    <select className="select select-bordered w-full" {...register('launch_mode')}>
                      <option value="standalone">{t('games.form.launch_mode_standalone')}</option>
                      <option value="xxmi_managed">{t('games.form.launch_mode_xxmi')}</option>
                    </select>
                  </div>

                  {/* Paths */}
                  <div className="form-control">
                    <label className="label">
                      <span className="label-text font-medium">{t('games.form.path_label')}</span>
                    </label>
                    <div className="join w-full">
                      <input
                        type="text"
                        className={`input input-bordered join-item w-full ${errors.mod_path ? 'input-error' : ''}`}
                        placeholder={t('games.form.path_placeholder')}
                        {...modPathField}
                        value={formatWindowsPath(modPathField.value ?? '')}
                      />
                      <button
                        type="button"
                        onClick={() => void pickFolder('mod_path')}
                        className="btn btn-primary join-item"
                      >
                        <FolderOpen size={18} />
                      </button>
                    </div>
                    {errors.mod_path && (
                      <span className="text-error text-xs mt-1">{errors.mod_path.message}</span>
                    )}
                    <div className="text-xs text-base-content/50 mt-1 ml-1">
                      {t('games.form.path_help')}
                    </div>
                  </div>

                  <div className="form-control">
                    <label className="label">
                      <span className="label-text font-medium">
                        {t('games.form.ready_to_move_label')}
                      </span>
                    </label>
                    <div className="join w-full">
                      <input
                        type="text"
                        className="input input-bordered join-item w-full"
                        placeholder={t('games.form.ready_to_move_placeholder')}
                        {...readyToMovePathField}
                        value={formatWindowsPath(readyToMovePathField.value ?? '')}
                      />
                      <button
                        type="button"
                        onClick={() => void pickFolder('ready_to_move_path')}
                        className="btn btn-neutral join-item"
                      >
                        <FolderOpen size={18} />
                      </button>
                    </div>
                    <div className="text-xs text-base-content/50 mt-1 ml-1">
                      {t('games.form.ready_to_move_help')}
                    </div>
                  </div>
                </>
              )}

              {!launchSetupMode && (
                <GameExecutableField
                  gameType={gameType}
                  value={executableField.value ?? ''}
                  xxmiRoots={[initialData?.instance_path ?? '', xxmiLauncher ?? '']}
                  disabled={isBusy}
                  onCandidateSelected={(candidate) => {
                    if (!modPathField.value?.trim() && candidate.suggested_mods_path) {
                      setValue('mod_path', formatWindowsPath(candidate.suggested_mods_path), {
                        shouldValidate: true,
                        shouldDirty: true,
                      });
                    }
                    if (!xxmiLauncherExeField.value?.trim() && candidate.xxmi_launcher_exe) {
                      setValue(
                        'xxmi_launcher_exe',
                        formatWindowsPath(candidate.xxmi_launcher_exe),
                        {
                          shouldValidate: true,
                          shouldDirty: true,
                        },
                      );
                    }
                  }}
                  onChange={(path, detected) => {
                    detectedExecutable.current = detected ? path : null;
                    executableField.onChange(path);
                  }}
                />
              )}
              <GameLaunchModeSection
                gameType={gameType}
                modsPath={modPathField.value ?? ''}
                launchMode={launchMode}
                standaloneLaunchTarget={standaloneLaunchTarget ?? 'direct_exe'}
                compactSetupMode={launchSetupMode}
                register={register}
                errors={errors}
                setValue={setValue}
                loaderExeField={loaderExeField}
                xxmiLauncherExeField={xxmiLauncherExeField}
                officialLauncherExeField={officialLauncherExeField}
                onPickExe={(field) => void pickExe(field)}
              />

              {!launchSetupMode && (
                <GamePreLaunchSection
                  preLaunchEnabled={preLaunchEnabled}
                  sessionActive={sessionActive}
                  register={register}
                  errors={errors}
                  setValue={setValue}
                  onError={setSubmitError}
                />
              )}

              {submitError && (
                <div className="alert alert-error py-2 text-sm" role="alert">
                  {submitError}
                </div>
              )}
              {isSourceMigrationPending && (
                <div className="alert alert-info py-2 text-sm" role="status">
                  <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
                  <span>{t('games.source_change_progress')}</span>
                </div>
              )}

              <div className="modal-action">
                <button type="button" className="btn" onClick={onClose} disabled={isBusy}>
                  {launchSetupMode ? t('games.form.cancel', 'Cancel') : t('page.back')}
                </button>
                <button
                  type="submit"
                  className="btn btn-primary"
                  data-testid="game-form-submit"
                  disabled={isBusy || !isValid}
                >
                  {launchSetupMode
                    ? t('games.form.save_and_launch', 'Save & Play')
                    : initialData
                      ? t('games.form.save')
                      : t('games.form.add_btn')}
                </button>
              </div>
            </>
          )}
        </form>
      </div>
    </dialog>
  );
}
