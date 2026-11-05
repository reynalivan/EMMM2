import { useDialogSync } from '../../../shared/lib/hooks/useDialogSync';
import { useEffect, useRef, useState } from 'react';
import { useController, useForm, useWatch } from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';
import * as z from 'zod';
import { open } from '@tauri-apps/plugin-dialog';
import { X, FolderOpen, LoaderCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { GameType, type GameConfig } from '@/entities/game';
import { pathsEqual } from '../../../shared/lib/pathKey';
import { formatAppError } from '../../../shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import {
  GameExecutableField,
  validateSelectedGameExecutables,
} from '@/features/game-executable-detection';

function getGameSchema(t: TFunction, existingModPaths: string[]) {
  return z
    .object({
      id: z.string().optional(),
      instance_path: z.string().optional(),
      name: z.string().min(1, t('games.form.validation.name_required')),
      game_type: z.nativeEnum(GameType),
      mod_path: z
        .string()
        .min(1, t('games.form.validation.path_required'))
        .refine((value) => !/[?*<>|]/.test(value), t('games.form.validation.path_invalid'))
        .refine(
          (value) => !existingModPaths.some((path) => pathsEqual(path, value)),
          t('games.form.validation.path_duplicate'),
        ),
      ready_to_move_path: z.string().nullable().optional(),
      launch_mode: z.enum(['standalone', 'xxmi_managed']),
      game_exe: z.string().nullable().optional(),
      loader_exe: z.string().nullable().optional(),
      xxmi_launcher_exe: z.string().nullable().optional(),
      launch_args: z.string().nullable().optional(),
    })
    .superRefine((data, context) => {
      if (data.launch_mode === 'xxmi_managed' && !data.xxmi_launcher_exe?.trim()) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['xxmi_launcher_exe'],
          message: t('games.form.validation.xxmi_required'),
        });
      }
    });
}

type GameFormData = z.infer<ReturnType<typeof getGameSchema>>;

interface GameFormModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: (game: GameConfig) => Promise<boolean>;
  initialData?: GameConfig | null;
  existingModPaths: string[];
  isSourceMigrationPending?: boolean;
}

export default function GameFormModal(props: GameFormModalProps) {
  return <GameFormSession key={`${props.isOpen}:${props.initialData?.id ?? 'new'}`} {...props} />;
}

function GameFormSession({
  isOpen,
  onClose,
  onSave,
  initialData,
  existingModPaths,
  isSourceMigrationPending = false,
}: GameFormModalProps) {
  const { t } = useTranslation('settings');
  const schema = getGameSchema(t, existingModPaths);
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
    defaultValues: {
      game_type: GameType.GIMI,
      launch_mode: 'standalone',
      game_exe: '',
      loader_exe: '',
      xxmi_launcher_exe: '',
      launch_args: '',
      ready_to_move_path: '',
    },
  });

  const dialogRef = useRef<HTMLDialogElement>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const sessionActive = useRef(isOpen);
  const isBusy = isSubmitting || isSourceMigrationPending;
  const launchMode = useWatch({ control, name: 'launch_mode' });
  const gameType = useWatch({ control, name: 'game_type' });
  const { field: executableField } = useController({ control, name: 'game_exe' });
  const { field: modPathField } = useController({ control, name: 'mod_path' });
  const { field: readyToMovePathField } = useController({
    control,
    name: 'ready_to_move_path',
  });
  const { field: loaderExeField } = useController({ control, name: 'loader_exe' });
  const { field: xxmiLauncherExeField } = useController({ control, name: 'xxmi_launcher_exe' });
  const xxmiLauncher = useWatch({ control, name: 'xxmi_launcher_exe' });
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
    if (isOpen) {
      setSubmitError(null);
      if (initialData) {
        reset({
          id: initialData.id,
          instance_path: initialData.instance_path || initialData.mod_path,
          name: initialData.name,
          game_type: initialData.game_type as GameType,
          mod_path: initialData.mod_path,
          ready_to_move_path: initialData.ready_to_move_path || '',
          launch_mode: initialData.launch_mode || 'standalone',
          game_exe: initialData.game_exe || '',
          loader_exe: initialData.loader_exe || '',
          xxmi_launcher_exe: initialData.xxmi_launcher_exe || '',
          launch_args: initialData.launch_args || '',
        });
      } else {
        reset({
          id: undefined,
          instance_path: '',
          name: '',
          game_type: GameType.GIMI,
          mod_path: '',
          ready_to_move_path: '',
          launch_mode: 'standalone',
          game_exe: '',
          loader_exe: '',
          xxmi_launcher_exe: '',
          launch_args: '',
        });
      }
    }
  }, [isOpen, initialData, reset]);

  const onSubmit = async (data: GameFormData) => {
    const gameConfig: GameConfig = {
      id: data.id || crypto.randomUUID(),
      name: data.name,
      game_type: data.game_type,
      instance_path: data.instance_path || data.mod_path,
      mod_path: data.mod_path,
      ready_to_move_path: data.ready_to_move_path || null,
      launch_mode: data.launch_mode,
      game_exe: data.game_exe?.trim() || null,
      loader_exe: data.launch_mode === 'standalone' ? data.loader_exe || null : null,
      xxmi_launcher_exe:
        data.launch_mode === 'xxmi_managed' ? data.xxmi_launcher_exe || null : null,
      launch_args: data.launch_args || null,
    };
    setSubmitError(null);
    try {
      await validateSelectedGameExecutables(
        [gameConfig],
        new Map(detectedExecutable.current ? [[gameConfig.id, detectedExecutable.current]] : []),
      );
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

  const pickExe = async (field: 'loader_exe' | 'xxmi_launcher_exe') => {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: t(
          field === 'loader_exe'
            ? 'games.form.validation.pick_loader_title'
            : 'games.form.validation.pick_xxmi_title',
        ),
        filters: [{ name: 'Executables', extensions: ['exe'] }],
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
      className="modal bg-overlay-mask"
      onCancel={(event) => {
        if (isBusy) event.preventDefault();
      }}
      onClose={() => {
        if (sessionActive.current && !isBusy) onClose();
      }}
    >
      <div className="w-full max-w-lg overflow-hidden rounded-lg border border-base-content/10 bg-base-100 shadow-none">
        <div className="flex items-center justify-between border-b border-base-content/10 bg-base-200 px-5 py-4">
          <h3 className="text-base font-medium">
            {initialData ? t('games.form.title_edit') : t('games.form.title_add')}
          </h3>
          <button onClick={onClose} className="btn btn-ghost btn-sm btn-square" disabled={isBusy}>
            <X size={20} />
          </button>
        </div>

        <form
          onSubmit={(event) => void handleSubmit(onSubmit)(event)}
          className={`p-6 space-y-4 ${isSourceMigrationPending ? 'pointer-events-none opacity-70' : ''}`}
        >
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
              <span className="label-text font-medium">{t('games.form.launch_mode_label')}</span>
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
              <span className="label-text font-medium">{t('games.form.ready_to_move_label')}</span>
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

          <GameExecutableField
            gameType={gameType}
            value={executableField.value ?? ''}
            xxmiRoots={[initialData?.instance_path ?? '', xxmiLauncher ?? '']}
            disabled={isBusy}
            onChange={(path, detected) => {
              detectedExecutable.current = detected ? path : null;
              executableField.onChange(path);
            }}
          />
          {launchMode === 'xxmi_managed' && (
            <div className="form-control">
              <label className="label">
                <span className="label-text font-medium">{t('games.form.xxmi_label')}</span>
              </label>
              <div className="join w-full">
                <input
                  type="text"
                  className={`input input-bordered join-item w-full ${errors.xxmi_launcher_exe ? 'input-error' : ''}`}
                  placeholder={t('games.form.xxmi_placeholder')}
                  {...xxmiLauncherExeField}
                  value={formatWindowsPath(xxmiLauncherExeField.value ?? '')}
                />
                <button
                  type="button"
                  onClick={() => pickExe('xxmi_launcher_exe')}
                  className="btn btn-neutral join-item"
                >
                  {t('games.form.browse')}
                </button>
              </div>
              {errors.xxmi_launcher_exe && (
                <span className="text-error text-xs mt-1">{errors.xxmi_launcher_exe.message}</span>
              )}
            </div>
          )}

          {launchMode === 'standalone' && (
            <div className="collapse collapse-arrow bg-base-200/30 border border-base-200 rounded-lg">
              <input type="checkbox" />
              <div className="collapse-title font-medium text-sm">
                {t('games.form.advanced_title')}
              </div>
              <div className="collapse-content space-y-3 pt-2">
                <div className="form-control">
                  <label className="label py-1">
                    <span className="label-text text-sm">{t('games.form.loader_label')}</span>
                  </label>
                  <div className="join w-full">
                    <input
                      type="text"
                      className="input input-bordered input-sm join-item w-full"
                      placeholder={t('games.form.loader_placeholder')}
                      {...loaderExeField}
                      value={formatWindowsPath(loaderExeField.value ?? '')}
                    />
                    <button
                      type="button"
                      onClick={() => pickExe('loader_exe')}
                      className="btn btn-neutral btn-sm join-item"
                    >
                      {t('games.form.browse')}
                    </button>
                  </div>
                </div>

                <div className="form-control">
                  <label className="label py-1">
                    <span className="label-text text-sm">{t('games.form.args_label')}</span>
                  </label>
                  <input
                    type="text"
                    className="input input-bordered input-sm w-full"
                    placeholder={t('games.form.args_placeholder')}
                    {...register('launch_args')}
                  />
                </div>
              </div>
            </div>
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
              {t('page.back')}
            </button>
            <button
              type="submit"
              className="btn btn-primary"
              data-testid="game-form-submit"
              disabled={isBusy || !isValid}
            >
              {initialData ? t('games.form.save') : t('games.form.add_btn')}
            </button>
          </div>
        </form>
      </div>
    </dialog>
  );
}
