import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ExternalLink,
  FileCode2,
  Folder,
  FolderOpen,
  LoaderCircle,
  RefreshCw,
  Search,
  X,
} from 'lucide-react';
import { open } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  ControllerRenderProps,
  FieldErrors,
  UseFormRegister,
  UseFormSetValue,
} from 'react-hook-form';
import { useTranslation } from 'react-i18next';
import { GameType, type DirectLoaderConfigStatusDto } from '@/entities/game';
import { discoverExecutables, validateExecutable } from '@/features/game-executable-detection';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { openSafeExternalUrl } from '@/shared/lib/externalUrl';
import { parseLauncherCommandInput } from '@/shared/lib/utils/launchCommand';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { toast } from '@/shared/ui/toast';
import type { GameFormData } from './gameFormSchema';

const OFFICIAL_LOADER_URL = 'https://github.com/bo3b/3Dmigoto/releases';
const OFFICIAL_ORFIX_URL = 'https://github.com/leotorrez/LeoTools';
const OFFICIAL_TEXFX_URL = 'https://github.com/SinsOfSeven/TexFx/releases';
const ORFIX_LABEL = 'ORFix';
const TEXFX_LABEL = 'TexFX';
const LOADER_EXAMPLE_DIR = 'D:\\Games\\3dmigoto';
const XXMI_PREFIX = 'XXMI';
const CORE_DIR_NAME = 'Core';
const MODS_DIR_NAME = 'Mods';
const BUFFER_VALUES_DIR_NAME = 'BufferValues';
const SHADER_FIXES_DIR_NAME = 'ShaderFixes';
const LOADER_EXE_NAME = '3DMigoto Loader.exe';
const D3D11_DLL_NAME = 'd3d11.dll';
const D3DX_INI_NAME = 'd3dx.ini';
const ORFIX_FILES = 'ORFix.ini, ORFixAPI.ini';
const TEXFX_DIR_NAME = 'TexFx-main';
const ORFIX_INI_NAME = 'ORFix.ini';
const ORFIX_API_INI_NAME = 'ORFixAPI.ini';

type WizardStep = 1 | 2 | 3;

interface PreviewEntry {
  name: string;
  kind: 'folder' | 'file';
  badge?: string;
}

interface PreviewColumn {
  path: string;
  badge: string;
  entries: PreviewEntry[];
  reason?: string;
}

function resolveImporterFolder(modsPath: string, gameType: GameType): string {
  const normalized = modsPath.replace(/\\/g, '/').replace(/\/+$/, '');
  const parts = normalized.split('/').filter(Boolean);
  if (parts.length >= 2 && parts[parts.length - 1]?.toLowerCase() === 'mods') {
    const parent = parts[parts.length - 2];
    if (parent && !parent.endsWith(':')) return parent;
  }
  return GameType[gameType] ?? 'GIMI';
}

function FolderComparisonPreview({
  label,
  here,
  notHere,
}: {
  label: string;
  here: PreviewColumn;
  notHere: PreviewColumn;
}) {
  return (
    <figure
      className="pointer-events-none select-none rounded-xl border border-dashed border-base-content/20 bg-base-200/45 p-2.5"
      aria-label={label}
    >
      <figcaption className="mb-2 flex items-center justify-between px-0.5 text-[10px] font-semibold uppercase tracking-wider text-base-content/45">
        <span>{label}</span>
        <span className="flex items-center gap-1" aria-hidden="true">
          <span className="h-1.5 w-1.5 rounded-full bg-base-content/20" />
          <span className="h-1.5 w-1.5 rounded-full bg-base-content/20" />
          <span className="h-1.5 w-1.5 rounded-full bg-base-content/20" />
        </span>
      </figcaption>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        <div className="flex flex-col overflow-hidden rounded-lg border border-success/35 bg-base-300/60 text-xs shadow-inner">
          <div className="flex items-center justify-between gap-1.5 border-b border-success/20 bg-success/10 px-2 py-1.5">
            <span className="flex min-w-0 items-center gap-1 font-mono text-[10px] font-medium text-base-content/85">
              <Folder size={11} className="shrink-0 text-warning/85" aria-hidden="true" />
              <span className="truncate">{here.path}</span>
            </span>
            <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-success/20 px-1.5 py-0.5 text-[10px] font-semibold text-success">
              <Check size={10} strokeWidth={2.5} aria-hidden="true" />
              {here.badge}
            </span>
          </div>
          <ul className="flex-1 space-y-0.5 p-1.5">
            {here.entries.map((entry) => (
              <li
                key={entry.name}
                className={`flex items-center gap-1.5 rounded px-1.5 py-0.5 ${
                  entry.badge
                    ? 'bg-primary/15 ring-1 ring-inset ring-primary/40'
                    : 'bg-success/5 opacity-90'
                }`}
              >
                {entry.kind === 'folder' ? (
                  <Folder size={12} className="shrink-0 text-warning/85" aria-hidden="true" />
                ) : (
                  <FileCode2
                    size={12}
                    className={
                      entry.badge ? 'shrink-0 text-primary' : 'shrink-0 text-base-content/60'
                    }
                    aria-hidden="true"
                  />
                )}
                <span
                  className={`truncate font-mono text-[11px] ${
                    entry.badge ? 'font-semibold text-primary' : 'text-base-content/85'
                  }`}
                >
                  {entry.name}
                </span>
                {entry.badge && (
                  <span className="ml-auto shrink-0 rounded bg-primary/20 px-1 py-px text-[9px] font-medium text-primary">
                    {entry.badge}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>

        <div className="flex flex-col overflow-hidden rounded-lg border border-error/30 bg-base-300/45 text-xs opacity-85 shadow-inner">
          <div className="flex items-center justify-between gap-1.5 border-b border-error/20 bg-error/10 px-2 py-1.5">
            <span className="flex min-w-0 items-center gap-1 font-mono text-[10px] font-medium text-base-content/75">
              <Folder size={11} className="shrink-0 text-warning/65" aria-hidden="true" />
              <span className="truncate">{notHere.path}</span>
            </span>
            <span className="inline-flex shrink-0 items-center gap-0.5 rounded bg-error/20 px-1.5 py-0.5 text-[10px] font-semibold text-error">
              <X size={10} strokeWidth={2.5} aria-hidden="true" />
              {notHere.badge}
            </span>
          </div>
          <ul className="flex-1 space-y-0.5 p-1.5">
            {notHere.entries.map((entry) => (
              <li
                key={entry.name}
                className="flex items-center gap-1.5 rounded px-1.5 py-0.5 opacity-70"
              >
                {entry.kind === 'folder' ? (
                  <Folder size={12} className="shrink-0 text-warning/60" aria-hidden="true" />
                ) : (
                  <FileCode2
                    size={12}
                    className="shrink-0 text-base-content/45"
                    aria-hidden="true"
                  />
                )}
                <span className="truncate font-mono text-[11px] line-through decoration-error/60">
                  {entry.name}
                </span>
              </li>
            ))}
          </ul>
          {notHere.reason && (
            <div className="border-t border-error/15 bg-error/5 px-2 py-1 text-[10px] text-error/90">
              {notHere.reason}
            </div>
          )}
        </div>
      </div>
    </figure>
  );
}

interface DirectLoaderSetupWizardProps {
  gameType: GameType;
  modsPath: string;
  standaloneLaunchTarget: GameFormData['standalone_launch_target'];
  isBusy: boolean;
  isValid: boolean;
  submitError: string | null;
  register: UseFormRegister<GameFormData>;
  errors: FieldErrors<GameFormData>;
  setValue: UseFormSetValue<GameFormData>;
  loaderExeField: ControllerRenderProps<GameFormData, 'loader_exe'>;
  executableField: ControllerRenderProps<GameFormData, 'game_exe'>;
  officialLauncherExeField: ControllerRenderProps<GameFormData, 'official_launcher_exe'>;
  xxmiRoots: string[];
  onGameExeChange: (path: string, detected: boolean) => void;
  onPickExe: (field: 'loader_exe' | 'official_launcher_exe') => void;
  onClose: () => void;
}

export function DirectLoaderSetupWizard({
  gameType,
  modsPath,
  standaloneLaunchTarget,
  isBusy,
  isValid,
  submitError,
  register,
  errors,
  setValue,
  loaderExeField,
  executableField,
  officialLauncherExeField,
  xxmiRoots,
  onGameExeChange,
  onPickExe,
  onClose,
}: DirectLoaderSetupWizardProps) {
  const { t } = useTranslation('settings');
  const [step, setStep] = useState<WizardStep>(1);
  const [status, setStatus] = useState<DirectLoaderConfigStatusDto | null>(null);
  const [checking, setChecking] = useState(false);
  const [isDetectingGame, setIsDetectingGame] = useState(false);
  const [autoDetectAttemptedFor, setAutoDetectAttemptedFor] = useState<GameType | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loaderPath = loaderExeField.value?.trim() ?? '';
  const trimmedModsPath = modsPath.trim();
  const gameExeValue = executableField.value?.trim() ?? '';
  const rootsKey = useMemo(
    () => JSON.stringify([...new Set(xxmiRoots.filter(Boolean))].sort()),
    [xxmiRoots],
  );

  const loaderFolderName = useMemo(() => {
    if (!loaderPath) return '3dmigoto';
    const normalized = loaderPath.replace(/\\/g, '/').replace(/\/+$/, '');
    const parts = normalized.split('/');
    if (parts.length >= 2) return parts[parts.length - 2] || '3dmigoto';
    return '3dmigoto';
  }, [loaderPath]);
  const importerFolder = useMemo(
    () => resolveImporterFolder(trimmedModsPath, gameType),
    [trimmedModsPath, gameType],
  );

  const runCheck = useCallback(async () => {
    if (!loaderPath || !trimmedModsPath) {
      setStatus(null);
      return;
    }
    const inspect = commands.inspectDirectLoaderConfig;
    if (typeof inspect !== 'function') {
      setStatus(null);
      return;
    }
    setChecking(true);
    try {
      const next = await Promise.resolve(inspect(loaderPath, trimmedModsPath));
      if (mountedRef.current) setStatus(next ?? null);
    } catch {
      if (mountedRef.current) setStatus(null);
    } finally {
      if (mountedRef.current) setChecking(false);
    }
  }, [loaderPath, trimmedModsPath]);

  useEffect(() => {
    void runCheck();
  }, [runCheck]);

  useEffect(() => {
    if (step !== 2) return;
    const onFocus = () => void runCheck();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [step, runCheck]);

  const runGameAutoDetect = useCallback(async () => {
    if (typeof commands.discoverGameExecutables !== 'function') {
      setAutoDetectAttemptedFor(gameType);
      return;
    }
    setIsDetectingGame(true);
    try {
      const parsedRoots = JSON.parse(rootsKey) as string[];
      const result = await Promise.resolve(
        discoverExecutables({
          game_types: [gameType],
          xxmi_roots: parsedRoots,
        }),
      );
      if (!mountedRef.current) return;
      const candidate = result?.candidates?.find((item) => item.game_type === gameType);
      if (!candidate) return;
      if (typeof commands.validateGameExecutable === 'function') {
        const validated = await Promise.resolve(
          validateExecutable({
            game_type: gameType,
            executable_path: candidate.executable_path,
          }),
        );
        if (!mountedRef.current) return;
        if (validated?.executable_path) {
          onGameExeChange(validated.executable_path, true);
        }
      } else {
        onGameExeChange(candidate.executable_path, true);
      }
    } catch {
      // Leave field empty so the user can browse manually.
    } finally {
      if (mountedRef.current) {
        setIsDetectingGame(false);
        setAutoDetectAttemptedFor(gameType);
      }
    }
  }, [gameType, rootsKey, onGameExeChange]);

  useEffect(() => {
    if (standaloneLaunchTarget !== 'direct_exe') return;
    if (gameExeValue) return;
    if (autoDetectAttemptedFor === gameType) return;
    void runGameAutoDetect();
  }, [standaloneLaunchTarget, gameExeValue, autoDetectAttemptedFor, gameType, runGameAutoDetect]);

  const handleOpenHelpersFolder = async () => {
    if (!loaderPath) return;
    try {
      await commands.openDirectLoaderHelpersFolder(loaderPath);
    } catch (error) {
      toast.error(formatAppError(error));
    }
  };

  const handleBrowseGameExe = async () => {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: t('games.form.validation.pick_exe_title'),
        filters: [{ name: t('games.executable_detection.file_filter'), extensions: ['exe'] }],
      });
      if (mountedRef.current && typeof selected === 'string') {
        onGameExeChange(selected, false);
      }
    } catch (error) {
      toast.error(formatAppError(error));
    }
  };

  const step1Done = Boolean(loaderPath) && Boolean(status?.d3dx_ini_found);
  const helpersReady = Boolean(status?.has_local_orfix && status?.has_local_texfx);

  const stepLabels: Array<{ id: WizardStep; label: string; done: boolean }> = [
    { id: 1, label: t('games.wizard.step_loader', 'Loader'), done: step1Done },
    { id: 2, label: t('games.wizard.step_helpers', 'Helpers'), done: helpersReady },
    { id: 3, label: t('games.wizard.step_play', 'Play'), done: false },
  ];

  const showGameExeFound = Boolean(gameExeValue);

  return (
    <div className="space-y-4">
      <ol
        className="flex items-center gap-2 text-xs"
        aria-label={t('games.wizard.steps_aria', 'Setup steps')}
      >
        {stepLabels.map((item, idx) => {
          const active = step === item.id;
          return (
            <li key={item.id} className="flex items-center gap-2">
              <button
                type="button"
                disabled={item.id > 1 && !loaderPath}
                onClick={() => setStep(item.id)}
                className={`inline-flex cursor-pointer items-center gap-1.5 rounded-full px-2.5 py-1 font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
                  active
                    ? 'bg-primary text-primary-content'
                    : item.done
                      ? 'bg-success/15 text-success'
                      : 'bg-base-200 text-base-content/65'
                }`}
              >
                <span className="tabular-nums">{item.id}</span>
                <span>{item.label}</span>
              </button>
              {idx < stepLabels.length - 1 && (
                <span className="h-px w-4 bg-base-content/15" aria-hidden="true" />
              )}
            </li>
          );
        })}
      </ol>

      {step === 1 && (
        <div className="space-y-3">
          <div className="flex items-start justify-between gap-2">
            <div className="space-y-1">
              <p className="text-xs text-base-content/80">
                {t(
                  'games.wizard.loader_desc',
                  'Download 3DMigoto, extract it to its own folder, then pick 3DMigoto Loader.exe.',
                )}
              </p>
              <p className="text-[11px] text-base-content/55">
                {t(
                  'games.wizard.loader_location_tip',
                  'Tip: Put it anywhere separate from XXMI (e.g. D:\\Games\\3dmigoto) so XXMI updates never overwrite it.',
                )}
              </p>
            </div>
            <button
              type="button"
              className="inline-flex shrink-0 cursor-pointer items-center gap-1 text-xs font-medium text-primary hover:underline"
              onClick={() => void openSafeExternalUrl(OFFICIAL_LOADER_URL)}
            >
              <span>{t('games.form.get_3dmigoto_link', 'Get 3DMigoto')}</span>
              <ExternalLink size={11} aria-hidden="true" />
            </button>
          </div>

          <FolderComparisonPreview
            label={t('games.wizard.explorer_example_label', 'Example — File Explorer')}
            here={{
              path: LOADER_EXAMPLE_DIR,
              badge: t('games.wizard.explorer_here', 'Here'),
              entries: [
                { name: SHADER_FIXES_DIR_NAME, kind: 'folder' },
                {
                  name: LOADER_EXE_NAME,
                  kind: 'file',
                  badge: t('games.wizard.explorer_select_short', 'Pick'),
                },
                { name: D3D11_DLL_NAME, kind: 'file' },
                { name: D3DX_INI_NAME, kind: 'file' },
              ],
            }}
            notHere={{
              path: `${XXMI_PREFIX}\\${importerFolder}`,
              badge: t('games.wizard.explorer_not_here', 'Not here'),
              entries: [
                { name: CORE_DIR_NAME, kind: 'folder' },
                { name: MODS_DIR_NAME, kind: 'folder' },
                { name: `${D3D11_DLL_NAME} (${XXMI_PREFIX})`, kind: 'file' },
              ],
              reason: t(
                'games.wizard.loader_conflict_reason',
                'DLL conflict / overwritten by XXMI updates',
              ),
            }}
          />

          <div className="form-control pt-1">
            <label className="label py-1">
              <span className="label-text text-sm font-medium">
                {t('games.form.loader_label_required', '3DMigoto Loader')}
              </span>
            </label>
            <div className="join w-full">
              <input
                type="text"
                autoFocus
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
          </div>

          {loaderPath && status && (
            <div
              className={`flex items-center gap-2 rounded-lg px-3 py-2 text-xs ${
                status.d3dx_ini_found ? 'bg-success/10 text-success' : 'bg-warning/10 text-warning'
              }`}
              role="status"
            >
              {status.d3dx_ini_found ? (
                <CheckCircle2 size={14} className="shrink-0" aria-hidden="true" />
              ) : (
                <AlertTriangle size={14} className="shrink-0" aria-hidden="true" />
              )}
              <span>
                {status.d3dx_ini_found
                  ? t(
                      'games.wizard.loader_verified',
                      'Loader ready — Mods\\BufferValues folder is ready for Step 2.',
                    )
                  : t(
                      'games.wizard.loader_missing_ini',
                      'd3dx.ini not found beside this loader. Extract the full 3DMigoto archive.',
                    )}
              </span>
            </div>
          )}
        </div>
      )}

      {step === 2 && (
        <div className="space-y-3">
          <div className="space-y-1">
            <p className="text-xs text-base-content/80">
              {t(
                'games.wizard.helpers_desc',
                'Download ORFix and TexFX, extract them, then place them inside Mods\\BufferValues.',
              )}
            </p>
            <p className="text-[11px] text-base-content/55">
              {t(
                'games.wizard.helpers_step_order',
                '1. Download & extract below  →  2. Open BufferValues & drop files in  →  3. Click Re-check.',
              )}
            </p>
          </div>

          <FolderComparisonPreview
            label={t('games.wizard.explorer_example_label', 'Example — File Explorer')}
            here={{
              path: `${loaderFolderName}\\${MODS_DIR_NAME}\\${BUFFER_VALUES_DIR_NAME}`,
              badge: t('games.wizard.explorer_here', 'Here'),
              entries: [
                { name: TEXFX_DIR_NAME, kind: 'folder' },
                { name: ORFIX_INI_NAME, kind: 'file' },
                { name: ORFIX_API_INI_NAME, kind: 'file' },
              ],
            }}
            notHere={{
              path: `${XXMI_PREFIX}\\${importerFolder}\\${MODS_DIR_NAME}\\${BUFFER_VALUES_DIR_NAME}`,
              badge: t('games.wizard.explorer_not_here', 'Not here'),
              entries: [
                { name: TEXFX_DIR_NAME, kind: 'folder' },
                { name: ORFIX_INI_NAME, kind: 'file' },
                { name: ORFIX_API_INI_NAME, kind: 'file' },
              ],
              reason: t(
                'games.wizard.helpers_conflict_reason',
                'Conflicts with Core\\ — auto-disabled by XXMI',
              ),
            }}
          />
          <p className="text-[11px] text-base-content/55">
            {t('games.wizard.helpers_mods_stay_note', {
              folder: `${importerFolder}\\${MODS_DIR_NAME}`,
              defaultValue: 'Your character mods stay in {{folder}} — no need to move them.',
            })}
          </p>

          <div className="space-y-2 rounded-lg border border-base-content/10 bg-base-200/30 p-3">
            {[
              {
                name: ORFIX_LABEL,
                ok: Boolean(status?.has_local_orfix),
                url: OFFICIAL_ORFIX_URL,
                files: ORFIX_FILES,
              },
              {
                name: TEXFX_LABEL,
                ok: Boolean(status?.has_local_texfx),
                url: OFFICIAL_TEXFX_URL,
                files: TEXFX_DIR_NAME,
              },
            ].map((helper) => (
              <div key={helper.name} className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2">
                  {helper.ok ? (
                    <CheckCircle2 size={14} className="text-success" aria-hidden="true" />
                  ) : (
                    <AlertTriangle size={14} className="text-warning" aria-hidden="true" />
                  )}
                  <span className="font-medium">{helper.name}</span>
                  <span className="text-[11px] text-base-content/50">({helper.files})</span>
                </div>
                {helper.ok ? (
                  <span className="text-[11px] font-medium text-success">
                    {t('games.wizard.helper_ready', 'Found')}
                  </span>
                ) : (
                  <button
                    type="button"
                    className="inline-flex cursor-pointer items-center gap-1 text-[11px] font-medium text-primary hover:underline"
                    onClick={() => void openSafeExternalUrl(helper.url)}
                  >
                    <span>{t('games.wizard.download', 'Download')}</span>
                    <ExternalLink size={10} aria-hidden="true" />
                  </button>
                )}
              </div>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              className="btn btn-neutral btn-xs gap-1.5"
              onClick={() => void handleOpenHelpersFolder()}
            >
              <FolderOpen size={12} aria-hidden="true" />
              <span>{t('games.wizard.open_helpers_folder', 'Open BufferValues folder')}</span>
            </button>
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1.5"
              disabled={checking}
              onClick={() => void runCheck()}
            >
              <RefreshCw
                size={12}
                className={checking ? 'animate-spin' : undefined}
                aria-hidden="true"
              />
              <span>{t('games.wizard.recheck', 'Re-check')}</span>
            </button>
          </div>
        </div>
      )}

      {step === 3 && (
        <div className="space-y-3">
          {standaloneLaunchTarget === 'direct_exe' && (
            <div className="space-y-1.5">
              {isDetectingGame ? (
                <div
                  className="flex items-center gap-2 rounded-lg bg-base-200/60 px-3 py-2 text-xs text-base-content/70"
                  role="status"
                >
                  <LoaderCircle size={13} className="animate-spin" aria-hidden="true" />
                  <span>{t('games.wizard.game_detecting', 'Detecting game location…')}</span>
                </div>
              ) : showGameExeFound ? (
                <div
                  className="flex items-start justify-between gap-3 rounded-lg border border-success/25 bg-success/10 px-3 py-2.5 text-xs"
                  role="status"
                >
                  <div className="flex min-w-0 items-start gap-2">
                    <CheckCircle2
                      size={15}
                      className="mt-0.5 shrink-0 text-success"
                      aria-hidden="true"
                    />
                    <div className="min-w-0">
                      <div className="font-medium text-success">
                        {t('games.wizard.game_found', 'Game detected at')}
                      </div>
                      <div
                        className="truncate font-mono text-[11px] text-base-content/80"
                        title={formatWindowsPath(gameExeValue)}
                      >
                        {formatWindowsPath(gameExeValue)}
                      </div>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs shrink-0 text-base-content/70 hover:text-base-content"
                    onClick={() => void handleBrowseGameExe()}
                  >
                    {t('games.wizard.game_change', 'Change')}
                  </button>
                </div>
              ) : (
                <div className="form-control">
                  <label className="label py-1">
                    <span className="label-text text-sm font-medium">
                      {t('games.wizard.game_exe_label', 'Game Executable')}
                    </span>
                  </label>
                  <div className="join w-full">
                    <input
                      type="text"
                      className={`input input-bordered input-sm join-item w-full ${errors.game_exe ? 'input-error' : ''}`}
                      placeholder={t('games.form.exe_placeholder')}
                      value={formatWindowsPath(executableField.value ?? '')}
                      disabled={isBusy}
                      onChange={(event) => onGameExeChange(event.target.value, false)}
                    />
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handleBrowseGameExe()}
                      className="btn btn-neutral btn-sm join-item"
                    >
                      {t('games.form.browse')}
                    </button>
                    <button
                      type="button"
                      disabled={isBusy || isDetectingGame}
                      onClick={() => void runGameAutoDetect()}
                      className="btn btn-outline btn-sm join-item gap-1"
                    >
                      <Search size={12} aria-hidden="true" />
                      <span>{t('games.wizard.retry_detect', 'Detect')}</span>
                    </button>
                  </div>
                  <p className="mt-1 text-[11px] text-base-content/55">
                    {t(
                      'games.wizard.game_exe_not_found',
                      'Game not detected automatically. Select the game .exe to start it.',
                    )}
                  </p>
                  {errors.game_exe && (
                    <span className="mt-1 text-xs text-error">{errors.game_exe.message}</span>
                  )}
                </div>
              )}
            </div>
          )}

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
                    {t(
                      'games.form.standalone_target_loader_only_hint',
                      'You open the game yourself',
                    )}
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
                  autoFocus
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
                <span className="mt-1 text-xs text-error">
                  {errors.official_launcher_exe.message}
                </span>
              )}
            </div>
          )}

          <div className="space-y-1 border-t border-base-content/10 pt-2 text-[11px] text-base-content/55">
            {!status?.includes_shared_mods && (
              <p>
                {t(
                  'games.wizard.mods_reused_note',
                  'Your existing Mods folder stays in place and is reused automatically.',
                )}
              </p>
            )}
            <p>
              {t(
                'games.wizard.play_dropdown_tip',
                'Next time, click Play ▼ → Direct Loader to launch in this mode.',
              )}
            </p>
          </div>
        </div>
      )}

      {submitError && (
        <div className="alert alert-error py-2 text-sm" role="alert">
          {submitError}
        </div>
      )}

      <div className="modal-action">
        {step === 1 ? (
          <button type="button" className="btn" onClick={onClose} disabled={isBusy}>
            {t('games.form.cancel', 'Cancel')}
          </button>
        ) : (
          <button
            type="button"
            className="btn"
            disabled={isBusy}
            onClick={() => setStep((prev) => (prev === 3 ? 2 : 1))}
          >
            {t('games.wizard.back', 'Back')}
          </button>
        )}

        {step < 3 ? (
          <button
            type="button"
            className="btn btn-primary"
            disabled={!loaderPath}
            onClick={() => setStep((prev) => (prev === 1 ? 2 : 3))}
          >
            {step === 2 && !helpersReady
              ? t('games.wizard.continue_anyway', 'Continue anyway')
              : t('games.wizard.next', 'Next')}
          </button>
        ) : (
          <button
            type="submit"
            className="btn btn-primary"
            data-testid="game-form-submit"
            disabled={isBusy || !isValid}
          >
            {t('games.form.save_and_launch', 'Save & Play')}
          </button>
        )}
      </div>
    </div>
  );
}
