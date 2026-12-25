import type {
  ControllerRenderProps,
  FieldErrors,
  UseFormRegister,
  UseFormSetValue,
} from 'react-hook-form';
import { useTranslation } from 'react-i18next';
import { XxmiInstallCard } from '@/features/game-executable-detection';
import { parseLauncherCommandInput } from '@/shared/lib/utils/launchCommand';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import type { GameFormData } from './gameFormSchema';

interface GameLaunchModeSectionProps {
  launchMode: GameFormData['launch_mode'];
  register: UseFormRegister<GameFormData>;
  errors: FieldErrors<GameFormData>;
  setValue: UseFormSetValue<GameFormData>;
  loaderExeField: ControllerRenderProps<GameFormData, 'loader_exe'>;
  xxmiLauncherExeField: ControllerRenderProps<GameFormData, 'xxmi_launcher_exe'>;
  onPickExe: (field: 'loader_exe' | 'xxmi_launcher_exe') => void;
}

export function GameLaunchModeSection({
  launchMode,
  register,
  errors,
  setValue,
  loaderExeField,
  xxmiLauncherExeField,
  onPickExe,
}: GameLaunchModeSectionProps) {
  const { t } = useTranslation('settings');

  if (launchMode === 'xxmi_managed') {
    return (
      <div className="space-y-3">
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
              onChange={(event) => {
                const parsed = parseLauncherCommandInput(event.target.value);
                xxmiLauncherExeField.onChange(parsed.path);
                if (parsed.args) {
                  setValue('launch_args', parsed.args, { shouldDirty: true });
                }
              }}
            />
            <button
              type="button"
              onClick={() => onPickExe('xxmi_launcher_exe')}
              className="btn btn-neutral join-item"
            >
              {t('games.form.browse')}
            </button>
          </div>
          {errors.xxmi_launcher_exe && (
            <span className="mt-1 text-xs text-error">{errors.xxmi_launcher_exe.message}</span>
          )}
          {!xxmiLauncherExeField.value?.trim() && (
            <XxmiInstallCard
              className="mt-2"
              onInstalled={(launcherExe) => {
                setValue('xxmi_launcher_exe', formatWindowsPath(launcherExe), {
                  shouldValidate: true,
                  shouldDirty: true,
                });
              }}
            />
          )}
        </div>

        <div className="form-control">
          <label className="label py-1">
            <span className="label-text text-sm">{t('games.form.args_label')}</span>
          </label>
          <input
            type="text"
            className="input input-bordered input-sm w-full font-mono"
            placeholder={t('games.form.xxmi_args_placeholder')}
            {...register('launch_args')}
          />
          <div className="ml-1 mt-1 text-xs text-base-content/50">
            {t('games.form.xxmi_custom_help')}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="collapse collapse-arrow rounded-lg border border-base-200 bg-base-200/30">
      <input type="checkbox" />
      <div className="collapse-title text-sm font-medium">{t('games.form.advanced_title')}</div>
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
              onChange={(event) => {
                const parsed = parseLauncherCommandInput(event.target.value);
                loaderExeField.onChange(parsed.path);
                if (parsed.args) {
                  setValue('launch_args', parsed.args, { shouldDirty: true });
                }
              }}
            />
            <button
              type="button"
              onClick={() => onPickExe('loader_exe')}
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
  );
}
