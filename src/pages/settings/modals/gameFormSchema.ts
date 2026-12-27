import * as z from 'zod';
import type { TFunction } from 'i18next';
import { GameType, type GameConfig } from '@/entities/game';
import { pathsEqual } from '../../../shared/lib/pathKey';

export function getGameSchema(
  t: TFunction,
  existingModPaths: string[],
  launchSetupMode?: 'standalone' | 'xxmi_managed' | null,
) {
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
      standalone_launch_target: z.enum(['direct_exe', 'official_launcher', 'loader_only']),
      official_launcher_exe: z.string().nullable().optional(),
      pre_launch: z
        .object({
          enabled: z.boolean(),
          executable_path: z.string(),
          args: z.string().nullable().optional(),
          working_dir: z.string().nullable().optional(),
          wait_for_exit: z.boolean(),
          timeout_secs: z.number().min(5).max(120),
          abort_launch_on_failure: z.boolean(),
          run_as_admin: z.boolean(),
        })
        .optional(),
    })
    .superRefine((data, context) => {
      if (
        (data.launch_mode === 'xxmi_managed' || launchSetupMode === 'xxmi_managed') &&
        !data.xxmi_launcher_exe?.trim()
      ) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['xxmi_launcher_exe'],
          message: t('games.form.validation.xxmi_required'),
        });
      }
      if (launchSetupMode === 'standalone' && !data.loader_exe?.trim()) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['loader_exe'],
          message: t(
            'games.form.validation.loader_required',
            'Loader executable is required for Direct Loader mode',
          ),
        });
      }
      if (
        launchSetupMode === 'standalone' &&
        data.standalone_launch_target === 'direct_exe' &&
        !data.game_exe?.trim()
      ) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['game_exe'],
          message: t(
            'games.form.validation.exe_required',
            'Game executable is required for direct launch',
          ),
        });
      }
      if (
        (data.launch_mode === 'standalone' || launchSetupMode === 'standalone') &&
        data.standalone_launch_target === 'official_launcher' &&
        !data.official_launcher_exe?.trim()
      ) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['official_launcher_exe'],
          message: t(
            'games.form.validation.official_launcher_required',
            'Official launcher executable is required',
          ),
        });
      }
      if (
        data.launch_mode === 'standalone' &&
        data.standalone_launch_target === 'loader_only' &&
        !data.loader_exe?.trim()
      ) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['loader_exe'],
          message: t(
            'games.form.validation.loader_required',
            'Loader executable is required for Loader Only mode',
          ),
        });
      }
      if (data.pre_launch?.enabled && !data.pre_launch.executable_path?.trim()) {
        context.addIssue({
          code: z.ZodIssueCode.custom,
          path: ['pre_launch', 'executable_path'],
          message: t(
            'games.form.validation.pre_launch_exe_required',
            'Executable path is required when hook is enabled',
          ),
        });
      }
    });
}

export type GameFormData = z.infer<ReturnType<typeof getGameSchema>>;

const DEFAULT_PRE_LAUNCH = {
  enabled: false,
  executable_path: '',
  args: '',
  working_dir: '',
  wait_for_exit: true,
  timeout_secs: 30,
  abort_launch_on_failure: true,
  run_as_admin: false,
};

export function buildDefaultGameFormValues(initialData?: GameConfig | null): GameFormData {
  if (!initialData) {
    return {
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
      standalone_launch_target: 'direct_exe',
      official_launcher_exe: '',
      pre_launch: { ...DEFAULT_PRE_LAUNCH },
    };
  }

  return {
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
    standalone_launch_target: initialData.standalone_launch_target || 'direct_exe',
    official_launcher_exe: initialData.official_launcher_exe || '',
    pre_launch: {
      enabled: initialData.pre_launch?.enabled ?? false,
      executable_path: initialData.pre_launch?.executable_path ?? '',
      args: initialData.pre_launch?.args ?? '',
      working_dir: initialData.pre_launch?.working_dir ?? '',
      wait_for_exit: initialData.pre_launch?.wait_for_exit ?? true,
      timeout_secs: initialData.pre_launch?.timeout_secs ?? 30,
      abort_launch_on_failure: initialData.pre_launch?.abort_launch_on_failure ?? true,
      run_as_admin: initialData.pre_launch?.run_as_admin ?? false,
    },
  };
}

export function toGameConfig(data: GameFormData): GameConfig {
  const preLaunch = data.pre_launch;
  const hasPreLaunch = Boolean(preLaunch?.enabled || preLaunch?.executable_path?.trim());

  return {
    id: data.id || crypto.randomUUID(),
    name: data.name,
    game_type: data.game_type,
    instance_path: data.instance_path || data.mod_path,
    mod_path: data.mod_path,
    ready_to_move_path: data.ready_to_move_path || null,
    launch_mode: data.launch_mode,
    game_exe: data.game_exe?.trim() || null,
    loader_exe: data.loader_exe?.trim() || null,
    xxmi_launcher_exe: data.xxmi_launcher_exe?.trim() || null,
    launch_args: data.launch_args?.trim() || null,
    standalone_launch_target: data.standalone_launch_target,
    official_launcher_exe: data.official_launcher_exe?.trim() || null,
    pre_launch: hasPreLaunch
      ? {
          enabled: Boolean(preLaunch?.enabled),
          executable_path: preLaunch?.executable_path?.trim() ?? '',
          args: preLaunch?.args?.trim() || null,
          working_dir: preLaunch?.working_dir?.trim() || null,
          wait_for_exit: Boolean(preLaunch?.wait_for_exit),
          timeout_secs: Math.min(120, Math.max(5, Number(preLaunch?.timeout_secs) || 30)),
          abort_launch_on_failure: Boolean(preLaunch?.abort_launch_on_failure),
          run_as_admin: Boolean(preLaunch?.run_as_admin),
        }
      : null,
  };
}
