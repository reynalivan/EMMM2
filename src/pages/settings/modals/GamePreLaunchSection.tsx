import type { RefObject } from 'react';
import type { FieldErrors, UseFormRegister, UseFormSetValue } from 'react-hook-form';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '../../../shared/lib/appError';
import type { GameFormData } from './gameFormSchema';

interface GamePreLaunchSectionProps {
  preLaunchEnabled: boolean;
  sessionActive: RefObject<boolean>;
  register: UseFormRegister<GameFormData>;
  errors: FieldErrors<GameFormData>;
  setValue: UseFormSetValue<GameFormData>;
  onError: (message: string) => void;
}

export function GamePreLaunchSection({
  preLaunchEnabled,
  sessionActive,
  register,
  errors,
  setValue,
  onError,
}: GamePreLaunchSectionProps) {
  const { t } = useTranslation('settings');

  const pickPreLaunchExe = async () => {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        filters: [
          {
            name: t('games.executable_detection.file_filter'),
            extensions: ['exe'],
          },
        ],
      });
      if (!sessionActive.current || typeof selected !== 'string') return;
      setValue('pre_launch.executable_path', selected, {
        shouldValidate: true,
        shouldDirty: true,
      });
    } catch (err) {
      if (sessionActive.current) onError(formatAppError(err));
    }
  };

  const pickPreLaunchWorkDir = async () => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (!sessionActive.current || typeof selected !== 'string') return;
      setValue('pre_launch.working_dir', selected, { shouldDirty: true });
    } catch (err) {
      if (sessionActive.current) onError(formatAppError(err));
    }
  };

  return (
    <div className="collapse collapse-arrow rounded-lg border border-base-200 bg-base-200/30">
      <input type="checkbox" />
      <div className="collapse-title flex items-center gap-2 text-sm font-medium">
        <span>{t('games.form.pre_launch_title', 'Pre-Launch Utility Hook')}</span>
        {preLaunchEnabled && (
          <span className="badge badge-success badge-xs">
            {t('common:status.enabled', 'Enabled')}
          </span>
        )}
      </div>
      <div className="collapse-content space-y-3 pt-2">
        <label className="flex cursor-pointer items-center justify-between gap-2 text-sm">
          <span>
            {t('games.form.pre_launch_enabled', 'Run pre-launch utility before game starts')}
          </span>
          <input
            type="checkbox"
            className="toggle toggle-primary toggle-sm"
            {...register('pre_launch.enabled')}
          />
        </label>

        <fieldset disabled={!preLaunchEnabled} className="space-y-3 disabled:opacity-55">
          <div className="form-control">
            <label className="label py-1">
              <span className="label-text text-sm">
                {t('games.form.pre_launch_exe', 'Executable (.exe)')}
              </span>
            </label>
            <div className="join w-full">
              <input
                type="text"
                className={`input input-bordered input-sm join-item w-full font-mono ${
                  errors.pre_launch?.executable_path ? 'input-error' : ''
                }`}
                placeholder={t(
                  'games.form.pre_launch_exe_placeholder',
                  'C:\\Tools\\FPSUnlocker.exe',
                )}
                {...register('pre_launch.executable_path')}
              />
              <button
                type="button"
                className="btn btn-neutral btn-sm join-item"
                onClick={() => void pickPreLaunchExe()}
              >
                {t('games.form.browse')}
              </button>
            </div>
            {errors.pre_launch?.executable_path && (
              <span className="mt-1 text-xs text-error">
                {errors.pre_launch.executable_path.message}
              </span>
            )}
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="form-control">
              <label className="label py-1">
                <span className="label-text text-xs">
                  {t('games.form.pre_launch_args', 'Arguments')}
                </span>
              </label>
              <input
                type="text"
                className="input input-bordered input-sm w-full font-mono"
                {...register('pre_launch.args')}
              />
            </div>
            <div className="form-control">
              <label className="label py-1">
                <span className="label-text text-xs">
                  {t('games.form.pre_launch_timeout', 'Timeout (5–120s)')}
                </span>
              </label>
              <input
                type="number"
                min={5}
                max={120}
                className={`input input-bordered input-sm w-full font-mono ${
                  errors.pre_launch?.timeout_secs ? 'input-error' : ''
                }`}
                {...register('pre_launch.timeout_secs', { valueAsNumber: true })}
              />
              {errors.pre_launch?.timeout_secs && (
                <span className="mt-1 text-xs text-error">
                  {t(
                    'games.form.validation.pre_launch_timeout_range',
                    'Timeout must be between 5 and 120 seconds',
                  )}
                </span>
              )}
            </div>
          </div>

          <div className="form-control">
            <label className="label py-1">
              <span className="label-text text-xs">
                {t('games.form.pre_launch_workdir', 'Working directory (optional)')}
              </span>
            </label>
            <div className="join w-full">
              <input
                type="text"
                className="input input-bordered input-sm join-item w-full font-mono"
                {...register('pre_launch.working_dir')}
              />
              <button
                type="button"
                className="btn btn-neutral btn-sm join-item"
                onClick={() => void pickPreLaunchWorkDir()}
              >
                {t('games.form.browse')}
              </button>
            </div>
          </div>

          <div className="flex flex-wrap gap-x-5 gap-y-2 text-xs">
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-primary checkbox-xs"
                {...register('pre_launch.wait_for_exit')}
              />
              <span>{t('games.form.pre_launch_wait', 'Wait for exit')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-warning checkbox-xs"
                {...register('pre_launch.abort_launch_on_failure')}
              />
              <span>{t('games.form.pre_launch_abort', 'Abort game launch on failure')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-secondary checkbox-xs"
                {...register('pre_launch.run_as_admin')}
              />
              <span>{t('games.form.pre_launch_admin', 'Run as administrator')}</span>
            </label>
          </div>
        </fieldset>
      </div>
    </div>
  );
}
