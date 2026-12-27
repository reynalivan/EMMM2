import { ExternalLink, Info } from 'lucide-react';
import { useEffect, useState } from 'react';
import type {
  ControllerRenderProps,
  FieldErrors,
  UseFormRegister,
  UseFormSetValue,
} from 'react-hook-form';
import { useTranslation } from 'react-i18next';
import {
  GameType,
  type DirectLoaderConfigStatusDto,
  type XxmiRuntimeStatusDto,
} from '@/entities/game';
import { XxmiInstallCard } from '@/features/game-executable-detection';
import { commands } from '@/shared/api/tauri/bindings';
import { openSafeExternalUrl } from '@/shared/lib/externalUrl';
import { parseLauncherCommandInput } from '@/shared/lib/utils/launchCommand';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import type { GameFormData } from './gameFormSchema';

const OFFICIAL_LOADER_URL = 'https://github.com/bo3b/3Dmigoto/releases';
const OFFICIAL_ORFIX_URL = 'https://github.com/leotorrez/LeoTools';
const OFFICIAL_TEXFX_URL = 'https://github.com/SinsOfSeven/TexFx/releases';
const ORFIX_LABEL = 'ORFix';
const TEXFX_LABEL = 'TexFX';

interface GameLaunchModeSectionProps {
  gameType: GameType;
  modsPath?: string;
  launchMode: GameFormData['launch_mode'];
  standaloneLaunchTarget: GameFormData['standalone_launch_target'];
  compactSetupMode?: 'standalone' | 'xxmi_managed' | null;
  register: UseFormRegister<GameFormData>;
  errors: FieldErrors<GameFormData>;
  setValue: UseFormSetValue<GameFormData>;
  loaderExeField: ControllerRenderProps<GameFormData, 'loader_exe'>;
  xxmiLauncherExeField: ControllerRenderProps<GameFormData, 'xxmi_launcher_exe'>;
  officialLauncherExeField: ControllerRenderProps<GameFormData, 'official_launcher_exe'>;
  onPickExe: (field: 'loader_exe' | 'xxmi_launcher_exe' | 'official_launcher_exe') => void;
}

export function GameLaunchModeSection({
  gameType,
  modsPath = '',
  launchMode,
  standaloneLaunchTarget,
  compactSetupMode = null,
  register,
  errors,
  setValue,
  loaderExeField,
  xxmiLauncherExeField,
  officialLauncherExeField,
  onPickExe,
}: GameLaunchModeSectionProps) {
  const { t } = useTranslation('settings');
  const [xxmiStatus, setXxmiStatus] = useState<XxmiRuntimeStatusDto | null>(null);
  const [directStatus, setDirectStatus] = useState<DirectLoaderConfigStatusDto | null>(null);
  const xxmiPath = xxmiLauncherExeField.value?.trim() ?? '';
  const loaderPath = loaderExeField.value?.trim() ?? '';
  const trimmedModsPath = modsPath.trim();

  useEffect(() => {
    if (!loaderPath || !trimmedModsPath) {
      setDirectStatus(null);
      return;
    }
    const inspect = commands.inspectDirectLoaderConfig;
    if (typeof inspect !== 'function') {
      setDirectStatus(null);
      return;
    }
    let cancelled = false;
    void Promise.resolve(inspect(loaderPath, trimmedModsPath))
      .then((status) => {
        if (!cancelled) setDirectStatus(status ?? null);
      })
      .catch(() => {
        if (!cancelled) setDirectStatus(null);
      });
    return () => {
      cancelled = true;
    };
  }, [loaderPath, trimmedModsPath]);

  useEffect(() => {
    if (!xxmiPath) {
      setXxmiStatus(null);
      return;
    }
    let cancelled = false;
    const inspect = commands.inspectXxmiRuntimeStatus;
    if (typeof inspect !== 'function') {
      setXxmiStatus(null);
      return;
    }
    void Promise.resolve(inspect(xxmiPath, gameType))
      .then((status) => {
        if (!cancelled) setXxmiStatus(status ?? null);
      })
      .catch(() => {
        if (!cancelled) setXxmiStatus(null);
      });
    return () => {
      cancelled = true;
    };
  }, [xxmiPath, gameType]);

  const xxmiFields = (
    <div className="space-y-3">
      <div className="form-control">
        <label className="label">
          <span className="label-text font-medium">{t('games.form.xxmi_label')}</span>
        </label>
        <div className="join w-full">
          <input
            type="text"
            autoFocus={compactSetupMode === 'xxmi_managed'}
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
        {xxmiStatus?.config_found && (
          <p className="mt-1.5 text-xs text-base-content/55">
            {xxmiStatus.importer_version
              ? t('games.form.xxmi_status_ready', {
                  version: xxmiStatus.importer_version,
                  defaultValue: `v${xxmiStatus.importer_version}`,
                })
              : null}
            {xxmiStatus.importer_version && xxmiStatus.core_libraries_detected ? ' · ' : ''}
            {xxmiStatus.core_libraries_detected
              ? t('games.form.xxmi_status_core_ready', 'Ready')
              : ''}
            {xxmiStatus.unsafe_mode ? (
              <span className="text-warning">
                {xxmiStatus.importer_version || xxmiStatus.core_libraries_detected ? ' · ' : ''}
                {t('games.form.xxmi_status_unsafe_on', 'Unsafe Mode: On')}
              </span>
            ) : null}
          </p>
        )}
        {launchMode === 'xxmi_managed' && !xxmiLauncherExeField.value?.trim() && (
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

      {launchMode === 'xxmi_managed' && (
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
      )}
    </div>
  );

  const missingHelpers =
    directStatus?.d3dx_ini_found &&
    (!directStatus.has_local_orfix || !directStatus.has_local_texfx);

  const directLoaderFields = (
    <div className="space-y-4">
      <div className="form-control">
        <label className="label py-1">
          <span className="label-text inline-flex items-center gap-1.5 text-sm font-medium">
            <span>
              {compactSetupMode === 'standalone' || standaloneLaunchTarget === 'loader_only'
                ? t('games.form.loader_label_required', '3DMigoto Loader')
                : t('games.form.loader_label')}
            </span>
            <span
              className="inline-flex cursor-help text-base-content/45 hover:text-base-content/75"
              title={t(
                'games.form.standalone_folder_tip',
                "Keep in a separate folder from XXMI so updates don't overwrite it.",
              )}
            >
              <Info size={13} aria-hidden="true" />
            </span>
          </span>
          <button
            type="button"
            className="inline-flex cursor-pointer items-center gap-1 text-xs text-primary hover:underline"
            onClick={() => void openSafeExternalUrl(OFFICIAL_LOADER_URL)}
          >
            <span>{t('games.form.get_3dmigoto_link', 'Get 3DMigoto')}</span>
            <ExternalLink size={11} aria-hidden="true" />
          </button>
        </label>
        <div className="join w-full">
          <input
            type="text"
            autoFocus={compactSetupMode === 'standalone' && !loaderExeField.value?.trim()}
            className={`input input-bordered input-sm join-item w-full ${errors.loader_exe ? 'input-error' : ''}`}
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
        {errors.loader_exe && (
          <span className="mt-1 text-xs text-error">{errors.loader_exe.message}</span>
        )}

        {directStatus?.d3dx_ini_found && (
          <div className="mt-2 space-y-1 text-xs">
            <p
              className={
                directStatus.includes_shared_mods ? 'text-success' : 'text-base-content/65'
              }
            >
              {directStatus.includes_shared_mods
                ? t('games.form.direct_mods_ok', '✓ Mods folder connected')
                : t(
                    'games.form.direct_mods_auto_connect',
                    'Will connect your Mods folder automatically when you save.',
                  )}
            </p>
            {missingHelpers && (
              <p className="text-[11px] leading-relaxed text-base-content/55">
                {t('games.form.direct_helpers_label', 'Optional helpers:')}{' '}
                {!directStatus.has_local_orfix && (
                  <button
                    type="button"
                    className="inline-flex cursor-pointer items-center gap-0.5 font-medium text-primary hover:underline"
                    onClick={() => void openSafeExternalUrl(OFFICIAL_ORFIX_URL)}
                  >
                    <span>{ORFIX_LABEL}</span>
                    <ExternalLink size={10} aria-hidden="true" />
                  </button>
                )}
                {!directStatus.has_local_orfix && !directStatus.has_local_texfx && ' · '}
                {!directStatus.has_local_texfx && (
                  <button
                    type="button"
                    className="inline-flex cursor-pointer items-center gap-0.5 font-medium text-primary hover:underline"
                    onClick={() => void openSafeExternalUrl(OFFICIAL_TEXFX_URL)}
                  >
                    <span>{TEXFX_LABEL}</span>
                    <ExternalLink size={10} aria-hidden="true" />
                  </button>
                )}
                <span className="block">
                  {t(
                    'games.form.direct_helpers_hint',
                    "Save them in this loader's Mods/BufferValues folder (not XXMI's Mods folder).",
                  )}
                </span>
              </p>
            )}
          </div>
        )}
      </div>

      <div className="form-control">
        <label className="label py-1">
          <span className="label-text text-sm font-medium">
            {t('games.form.standalone_target_label', 'When you click Play')}
          </span>
        </label>
        <div className="space-y-2">
          <label className="flex cursor-pointer items-center gap-2.5 text-xs text-base-content/85">
            <input
              type="radio"
              className="radio radio-xs"
              value="direct_exe"
              {...register('standalone_launch_target')}
            />
            <span>{t('games.form.standalone_target_direct', 'Start game automatically')}</span>
          </label>
          <label className="flex cursor-pointer items-center gap-2.5 text-xs text-base-content/85">
            <input
              type="radio"
              className="radio radio-xs"
              value="official_launcher"
              {...register('standalone_launch_target')}
            />
            <span>
              {t('games.form.standalone_target_official', 'Open game launcher (e.g. HoYoPlay)')}
            </span>
          </label>
          <label className="flex cursor-pointer items-start gap-2.5 text-xs text-base-content/85">
            <input
              type="radio"
              className="radio radio-xs mt-0.5"
              value="loader_only"
              {...register('standalone_launch_target')}
            />
            <span>
              <span className="block">
                {t('games.form.standalone_target_loader_only', 'Start loader only')}
              </span>
              <span className="text-[11px] text-base-content/50">
                {t('games.form.standalone_target_loader_only_hint', 'You open the game yourself')}
              </span>
            </span>
          </label>
        </div>
      </div>

      {standaloneLaunchTarget === 'official_launcher' && (
        <div className="form-control">
          <label className="label py-1">
            <span className="label-text text-sm">
              {t('games.form.official_launcher_label', 'Game Launcher (.exe, .lnk)')}
            </span>
          </label>
          <div className="join w-full">
            <input
              type="text"
              autoFocus={
                compactSetupMode === 'standalone' &&
                Boolean(loaderExeField.value?.trim()) &&
                !officialLauncherExeField.value?.trim()
              }
              className={`input input-bordered input-sm join-item w-full ${errors.official_launcher_exe ? 'input-error' : ''}`}
              placeholder={t(
                'games.form.official_launcher_placeholder',
                'D:/Games/HoYoPlay/launcher.exe',
              )}
              {...officialLauncherExeField}
              value={formatWindowsPath(officialLauncherExeField.value ?? '')}
            />
            <button
              type="button"
              onClick={() => onPickExe('official_launcher_exe')}
              className="btn btn-neutral btn-sm join-item"
            >
              {t('games.form.browse')}
            </button>
          </div>
          {errors.official_launcher_exe && (
            <span className="mt-1 text-xs text-error">{errors.official_launcher_exe.message}</span>
          )}
        </div>
      )}

      {launchMode === 'standalone' && standaloneLaunchTarget === 'direct_exe' && (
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
      )}
    </div>
  );

  if (compactSetupMode === 'xxmi_managed') {
    return xxmiFields;
  }

  if (compactSetupMode === 'standalone') {
    return directLoaderFields;
  }

  if (launchMode === 'xxmi_managed') {
    return (
      <div className="space-y-3">
        {xxmiFields}
        <div className="collapse collapse-arrow rounded-lg border border-base-200 bg-base-200/30">
          <input type="checkbox" />
          <div className="collapse-title text-sm font-medium">
            {t('games.form.alternate_direct_title', 'Alternate Launch: Direct Loader (Optional)')}
          </div>
          <div className="collapse-content pt-2">{directLoaderFields}</div>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-3">
      <div className="collapse collapse-arrow rounded-lg border border-base-200 bg-base-200/30">
        <input type="checkbox" defaultChecked />
        <div className="collapse-title text-sm font-medium">{t('games.form.advanced_title')}</div>
        <div className="collapse-content pt-2">{directLoaderFields}</div>
      </div>

      <div className="collapse collapse-arrow rounded-lg border border-base-200 bg-base-200/30">
        <input type="checkbox" />
        <div className="collapse-title text-sm font-medium">
          {t('games.form.alternate_xxmi_title', 'Alternate Launch: XXMI Launcher (Optional)')}
        </div>
        <div className="collapse-content pt-2">{xxmiFields}</div>
      </div>
    </div>
  );
}
