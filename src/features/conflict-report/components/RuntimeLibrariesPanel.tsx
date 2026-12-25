import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type CoreLibraryStatusDto,
  type ManagedLibraryUpdateDto,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { buildIgnoredItemKey } from '@/shared/lib/diagnosticsIgnore';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';
import { useDiagnosticsIgnored } from '../hooks/useDiagnosticsIgnored';
import { LibraryCopyList } from './LibraryCopyList';

const MANAGED_HELPER_IDS = new Set(['orfix', 'region', 'offset', 'texdebugger']);
const LEOTOOLS_RELEASES_URL = 'https://github.com/leotorrez/LeoTools/tree/main/releases';

type LibraryFilter = 'all' | 'issues' | 'missing' | 'active';

interface RuntimeLibrariesPanelProps {
  gameId: string | null;
  hideDiagnosticsBanner?: boolean;
}

function joinImporterPath(root: string, relPath: string): string {
  const base = root.replace(/[\\/]+$/, '');
  const cleanRel = relPath.replace(/^[\\/]+/, '').replace(/\//g, '\\');
  if (cleanRel.toLowerCase().startsWith('core\\')) {
    return `${base}\\${cleanRel}`;
  }
  return `${base}\\Mods\\${cleanRel}`;
}

function parentDir(fullPath: string): string {
  const normalized = fullPath.replace(/\//g, '\\');
  const idx = normalized.lastIndexOf('\\');
  return idx > 2 ? normalized.slice(0, idx) : normalized;
}

function hasLibraryConflict(lib: CoreLibraryStatusDto): boolean {
  return lib.shadowed_in_mods || lib.duplicate_in_mods;
}

export function RuntimeLibrariesPanel({
  gameId,
  hideDiagnosticsBanner = false,
}: RuntimeLibrariesPanelProps) {
  const { t } = useTranslation(['settings']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const [busyKeys, setBusyKeys] = useState<Set<string>>(() => new Set());
  const [updatesById, setUpdatesById] = useState<Record<string, ManagedLibraryUpdateDto>>({});
  const [filter, setFilter] = useState<LibraryFilter>('all');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const { ignoredItems, toggleIgnored } = useDiagnosticsIgnored(gameId);
  const gameIdRef = useRef(gameId);
  useEffect(() => {
    gameIdRef.current = gameId;
    setBusyKeys(new Set());
    setUpdatesById({});
    setFilter('all');
    setSelectedId(null);
  }, [gameId]);

  const statusQuery = useQuery({
    queryKey: ['runtimeLibraryStatus', gameId],
    queryFn: () => commands.getRuntimeLibraryStatus(gameId!),
    enabled: Boolean(gameId),
    staleTime: 30_000,
  });

  const runLibraryAction = async (
    key: string,
    task: (targetGameId: string) => Promise<void>,
    extraKeys: readonly (readonly unknown[])[] = [],
  ) => {
    const targetGameId = gameId;
    if (!targetGameId) return;
    setBusyKeys((prev) => {
      const next = new Set(prev);
      next.add(key);
      return next;
    });
    try {
      await task(targetGameId);
      if (extraKeys.length > 0) {
        const tasks: Promise<unknown>[] = [
          publishQueryInvalidations(queryClient, [...extraKeys], 'active'),
        ];
        if (gameIdRef.current === targetGameId) {
          tasks.push(statusQuery.refetch());
        }
        await Promise.all(tasks);
      }
    } catch (error) {
      if (gameIdRef.current === targetGameId) {
        addToast('error', formatAppError(error));
      }
    } finally {
      if (gameIdRef.current === targetGameId) {
        setBusyKeys((prev) => {
          if (!prev.has(key)) return prev;
          const next = new Set(prev);
          next.delete(key);
          return next;
        });
      }
    }
  };

  const handleToggle = (target: 'debugger_ini' | 'tex_fx_includes', enabled: boolean) =>
    runLibraryAction(target, async () => {
      const result = await commands.setRuntimeIncludeEnabled(gameId!, target, enabled);
      addToast('success', result.message);
    }, [
      ['keyviewerRuntimeDiagnostics', gameId],
      ['keyviewerPreview', gameId],
      ['workspaceModDiagnostics', gameId],
    ]);

  const handleQuarantineCopy = (relativePath: string) =>
    runLibraryAction(relativePath, async () => {
      const result = await commands.resolveShadowingLibrary(gameId!, relativePath);
      addToast(
        'success',
        t('settings:maintenance.runtime_libraries.quarantined', {
          path: result.disabled_path,
        }),
      );
    }, [['workspaceModDiagnostics', gameId]]);

  const handleInstallManaged = (libraryId: string) =>
    runLibraryAction(
      `install:${libraryId}`,
      async () => {
        const result = await commands.installManagedRuntimeLibrary(gameId!, libraryId);
        addToast(
          'success',
          t('settings:maintenance.runtime_libraries.installed_helper', {
            files: result.installed_files.join(', '),
          }),
        );
      },
      [['workspaceModDiagnostics', gameId]],
    );

  const handleCheckUpdates = () =>
    runLibraryAction('check-updates', async (targetGameId) => {
      const updates = await commands.checkManagedLibraryUpdates(targetGameId);
      if (gameIdRef.current !== targetGameId) return;
      const next: Record<string, ManagedLibraryUpdateDto> = {};
      for (const item of updates) {
        next[item.library_id] = item;
      }
      setUpdatesById(next);
      const count = updates.filter((u) => u.update_available).length;
      addToast(
        count > 0 ? 'info' : 'success',
        count > 0
          ? t('settings:maintenance.runtime_libraries.updates_found', { count })
          : t('settings:maintenance.runtime_libraries.up_to_date'),
      );
    });

  const handleOpenFolder = async (absPath: string) => {
    if (!gameId) return;
    try {
      await commands.openInExplorer(gameId, absPath);
    } catch (error) {
      addToast('error', formatAppError(error));
    }
  };

  const handleToggleIgnore = (libId: string) => {
    toggleIgnored('libraries', libId);
  };

  const data = statusQuery.data;
  const libraries = useMemo(() => data?.libraries ?? [], [data?.libraries]);

  const isLibIgnored = (id: string) => ignoredItems.has(buildIgnoredItemKey('libraries', id));

  const sortedLibraries = useMemo(() => {
    return [...libraries].sort((a, b) => {
      const aConflict =
        hasLibraryConflict(a) && !ignoredItems.has(buildIgnoredItemKey('libraries', a.id)) ? 0 : 1;
      const bConflict =
        hasLibraryConflict(b) && !ignoredItems.has(buildIgnoredItemKey('libraries', b.id)) ? 0 : 1;
      if (aConflict !== bConflict) return aConflict - bConflict;
      const aInstalled = a.source !== 'missing' ? 0 : 1;
      const bInstalled = b.source !== 'missing' ? 0 : 1;
      if (aInstalled !== bInstalled) return aInstalled - bInstalled;
      return a.display_name.localeCompare(b.display_name);
    });
  }, [libraries, ignoredItems]);

  const counts = useMemo(() => {
    let installed = 0;
    let issues = 0;
    let missing = 0;
    for (const lib of libraries) {
      if (lib.source === 'missing') {
        missing += 1;
      } else {
        installed += 1;
      }
      if (hasLibraryConflict(lib) && !ignoredItems.has(buildIgnoredItemKey('libraries', lib.id))) {
        issues += 1;
      }
    }
    return { installed, issues, missing };
  }, [libraries, ignoredItems]);

  const filteredLibraries = useMemo(() => {
    return sortedLibraries.filter((lib) => {
      if (filter === 'issues') {
        return (
          hasLibraryConflict(lib) && !ignoredItems.has(buildIgnoredItemKey('libraries', lib.id))
        );
      }
      if (filter === 'missing') return lib.source === 'missing';
      if (filter === 'active') return lib.source !== 'missing';
      return true;
    });
  }, [sortedLibraries, filter, ignoredItems]);

  const activeLib = useMemo(() => {
    if (selectedId) {
      const match = filteredLibraries.find((lib) => lib.id === selectedId);
      if (match) return match;
    }
    return filteredLibraries[0] ?? sortedLibraries[0] ?? null;
  }, [filteredLibraries, selectedId, sortedLibraries]);

  if (statusQuery.isError) {
    return (
      <div role="alert" className="alert alert-error py-2 text-xs">
        <span>{formatAppError(statusQuery.error)}</span>
      </div>
    );
  }

  if (!data) {
    return null;
  }

  const updateCount = Object.values(updatesById).filter((u) => u.update_available).length;
  const activeLibIgnored = activeLib ? isLibIgnored(activeLib.id) : false;
  const activeLibConflict = activeLib ? hasLibraryConflict(activeLib) : false;
  const activeLibIsManaged = activeLib ? MANAGED_HELPER_IDS.has(activeLib.id) : false;
  const activeLibIsTexFx = activeLib?.id.toLowerCase() === 'texfx';
  const activeLibIsDebugger = activeLib?.id.toLowerCase() === 'texdebugger';
  const activeLibUpdate = activeLib ? updatesById[activeLib.id] : undefined;

  const activeLibFolder = activeLib
    ? activeLib.core_paths[0]
      ? parentDir(joinImporterPath(data.importer_root, activeLib.core_paths[0]))
      : activeLib.mods_paths[0]
        ? parentDir(joinImporterPath(data.importer_root, activeLib.mods_paths[0]))
        : `${data.importer_root.replace(/[\\/]+$/, '')}\\Mods`
    : null;

  const allFullPaths = activeLib
    ? [
        ...activeLib.core_paths.map((p) => ({
          location: 'core' as const,
          rel: p.startsWith('Core/') ? p : `Core/${p}`,
          abs: joinImporterPath(data.importer_root, p),
        })),
        ...activeLib.mods_paths.map((p) => ({
          location: 'mods' as const,
          rel: p,
          abs: joinImporterPath(data.importer_root, p),
        })),
      ]
    : [];

  return (
    <div className="flex min-h-0 flex-1 flex-col text-xs">
      {!hideDiagnosticsBanner && data.diagnostics.length > 0 && (
        <div role="alert" className="alert alert-warning mx-4 mt-3 py-2 text-xs sm:mx-5">
          <AlertTriangle size={14} className="shrink-0" aria-hidden="true" />
          <ul className="list-disc space-y-0.5 pl-4">
            {data.diagnostics.map((msg) => (
              <li key={msg}>{msg}</li>
            ))}
          </ul>
        </div>
      )}

      <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-[248px_minmax(0,1fr)]">
        {/* Left Navigation & Mini Status Overview */}
        <aside className="flex min-h-0 flex-col border-b border-base-content/10 bg-base-200/30 md:border-b-0 md:border-r">
          <div className="space-y-2.5 border-b border-base-content/10 p-3">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] tabular-nums text-base-content/70">
              <span className="inline-flex items-center gap-1">
                <span className="h-1.5 w-1.5 rounded-full bg-success" aria-hidden="true" />
                {t('settings:maintenance.runtime_libraries.count_ready', {
                  count: counts.installed,
                  defaultValue: '{{count}} Ready',
                })}
              </span>
              {counts.issues > 0 && (
                <span className="inline-flex items-center gap-1 text-warning">
                  <span className="h-1.5 w-1.5 rounded-full bg-warning" aria-hidden="true" />
                  {t('settings:maintenance.runtime_libraries.count_issues', {
                    count: counts.issues,
                    defaultValue: '{{count}} Issues',
                  })}
                </span>
              )}
              <span className="inline-flex items-center gap-1.5 text-base-content/60">
                <span className="h-1.5 w-1.5 rounded-full bg-base-content/35" aria-hidden="true" />
                {t('settings:maintenance.runtime_libraries.count_missing', {
                  count: counts.missing,
                  defaultValue: '{{count}} missing',
                })}
              </span>
            </div>

            <div className="flex flex-wrap gap-1">
              {(
                [
                  ['all', `All ${libraries.length}`],
                  ['issues', `Issues ${counts.issues}`],
                  ['missing', `Missing ${counts.missing}`],
                  ['active', `Active ${counts.installed}`],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  onClick={() => setFilter(value)}
                  className={`rounded-md px-2.5 py-1 text-[11px] font-medium tabular-nums transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none ${
                    filter === value
                      ? 'bg-base-content/12 text-base-content'
                      : 'text-base-content/65 hover:bg-base-content/6 hover:text-base-content'
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          <nav
            aria-label={t('settings:maintenance.runtime_libraries.title')}
            className="max-h-52 flex-1 space-y-0.5 overflow-y-auto p-2 md:max-h-[58vh]"
          >
            {filteredLibraries.length === 0 ? (
              <p className="px-2 py-4 text-center text-[11px] text-base-content/50">
                {t('settings:maintenance.runtime_libraries.healthy')}
              </p>
            ) : (
              filteredLibraries.map((lib) => {
                const selected = activeLib?.id === lib.id;
                const conflict = hasLibraryConflict(lib);
                const ignored = isLibIgnored(lib.id);
                const updateAvail = Boolean(updatesById[lib.id]?.update_available);
                const copyCount =
                  lib.copies?.length || lib.core_paths.length + lib.mods_paths.length;
                return (
                  <button
                    key={lib.id}
                    type="button"
                    onClick={() => setSelectedId(lib.id)}
                    className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left transition-colors ${
                      selected
                        ? 'bg-base-content/10 font-medium text-base-content'
                        : 'text-base-content/75 hover:bg-base-content/5'
                    }`}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <span
                        className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                          ignored
                            ? 'bg-success/60'
                            : conflict
                              ? 'bg-warning'
                              : lib.source !== 'missing'
                                ? 'bg-success'
                                : 'bg-base-content/25'
                        }`}
                        aria-hidden="true"
                      />
                      <span className="truncate">{lib.display_name}</span>
                    </span>
                    <span className="inline-flex shrink-0 items-center gap-1 text-[11px] tabular-nums text-base-content/60">
                      {ignored ? (
                        t('settings:diagnostics.status.ignored')
                      ) : conflict ? (
                        <>
                          <AlertTriangle size={12} className="text-warning" aria-hidden="true" />
                          <span>{copyCount}</span>
                        </>
                      ) : updateAvail ? (
                        <RefreshCw size={11} className="text-info" aria-hidden="true" />
                      ) : lib.id.toLowerCase() === 'texfx' && data.texfx_present ? (
                        data.texfx_includes_enabled ? (
                          'ON'
                        ) : (
                          'OFF'
                        )
                      ) : lib.source === 'missing' ? (
                        'Missing'
                      ) : (
                        t(`settings:maintenance.runtime_libraries.sources.${lib.source}`)
                      )}
                    </span>
                  </button>
                );
              })
            )}
          </nav>

          <div className="border-t border-base-content/10 p-2.5">
            <button
              type="button"
              className="btn btn-ghost btn-xs w-full justify-start gap-1.5 text-base-content/70"
              disabled={busyKeys.has('check-updates')}
              onClick={() => void handleCheckUpdates()}
            >
              <RefreshCw
                size={12}
                aria-hidden="true"
                className={busyKeys.has('check-updates') ? 'animate-spin' : undefined}
              />
              {t('settings:maintenance.runtime_libraries.check_updates')}
              {updateCount > 0 && (
                <span className="badge badge-info badge-soft badge-xs ml-auto">{updateCount}</span>
              )}
            </button>
          </div>
        </aside>

        {/* Right Detail Pane */}
        <section className="min-h-0 overflow-y-auto p-4 sm:p-5">
          {!activeLib ? (
            <div className="flex h-full items-center justify-center py-10 text-base-content/50">
              {t('settings:maintenance.runtime_libraries.healthy')}
            </div>
          ) : (
            <div className="space-y-4">
              {/* Header */}
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h3 className="text-sm font-semibold text-base-content">
                      {activeLib.display_name}
                    </h3>
                    <span
                      className={`badge badge-xs ${
                        activeLibIgnored
                          ? 'badge-success badge-soft'
                          : activeLibConflict
                            ? 'badge-warning badge-soft'
                            : activeLib.source !== 'missing'
                              ? 'badge-success badge-soft'
                              : 'badge-ghost'
                      }`}
                    >
                      {activeLibIgnored
                        ? t('settings:diagnostics.status.ignored')
                        : activeLib.duplicate_in_mods && !activeLib.shadowed_in_mods
                          ? t('settings:maintenance.runtime_libraries.duplicate_badge', {
                              count: activeLib.mods_paths.length,
                            })
                          : t(`settings:maintenance.runtime_libraries.sources.${activeLib.source}`)}
                    </span>
                  </div>
                  <p className="mt-0.5 text-[11px] text-base-content/65">
                    {activeLibConflict
                      ? 'Multiple copies detected. Keep the recommended Core copy and disable extras in Mods/'
                      : activeLib.source === 'missing'
                        ? activeLibIsManaged
                          ? 'Managed helper available for install into Mods/BufferValues/'
                          : 'Optional helper not detected in Core/ or Mods/'
                        : 'Installed and ready for this game'}
                  </p>
                </div>
              </div>

              {/* Contextual Toggle: TexFX */}
              {activeLibIsTexFx && data.texfx_present && (
                <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-base-content/10 bg-base-200/35 px-3 py-2.5">
                  <div className="min-w-0">
                    <p className="font-medium text-base-content">
                      {t(
                        'settings:maintenance.runtime_libraries.texfx_includes_title',
                        'Core TexFX includes',
                      )}
                    </p>
                    <p className="text-[11px] text-base-content/65">
                      {data.texfx_includes_enabled
                        ? 'Active (includes.ini is enabled in Core/TexFX)'
                        : 'Folder found, but includes are disabled (disabled_includes.ini)'}
                    </p>
                  </div>
                  <label className="flex shrink-0 cursor-pointer items-center gap-2">
                    <span className="text-[11px] font-medium text-base-content/75">
                      {data.texfx_includes_enabled ? 'ON' : 'OFF'}
                    </span>
                    <input
                      type="checkbox"
                      role="switch"
                      className="toggle toggle-sm toggle-success"
                      checked={data.texfx_includes_enabled}
                      disabled={busyKeys.has('tex_fx_includes')}
                      onChange={() =>
                        void handleToggle('tex_fx_includes', !data.texfx_includes_enabled)
                      }
                    />
                  </label>
                </div>
              )}

              {/* Contextual Toggle: Debugger.ini */}
              {activeLibIsDebugger && data.debugger_toggle_available && (
                <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-base-content/10 bg-base-200/35 px-3 py-2.5">
                  <div className="min-w-0">
                    <p className="font-medium text-base-content">
                      {t(
                        'settings:maintenance.runtime_libraries.debugger_include_title',
                        'Debugger.ini loader include',
                      )}
                    </p>
                    <p className="text-[11px] text-base-content/65">
                      {data.debugger_active
                        ? 'Enabled in d3dx.ini. Disable when not debugging textures'
                        : 'Disabled (recommended for normal gameplay)'}
                    </p>
                  </div>
                  <label className="flex shrink-0 cursor-pointer items-center gap-2">
                    <span className="text-[11px] font-medium text-base-content/75">
                      {data.debugger_active ? 'ON' : 'OFF'}
                    </span>
                    <input
                      type="checkbox"
                      role="switch"
                      className="toggle toggle-sm toggle-warning"
                      checked={data.debugger_active}
                      disabled={busyKeys.has('debugger_ini')}
                      onChange={() => void handleToggle('debugger_ini', !data.debugger_active)}
                    />
                  </label>
                </div>
              )}

              {/* Global Debugger Notice when viewing another lib */}
              {!activeLibIsDebugger && data.debugger_toggle_available && data.debugger_active && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/35 bg-warning/5 px-3 py-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 text-warning">
                    <AlertTriangle size={13} aria-hidden="true" />
                    {t(
                      'settings:maintenance.runtime_libraries.debugger_active_banner',
                      'Debugger.ini is active in d3dx.ini',
                    )}
                  </span>
                  <button
                    type="button"
                    className="btn btn-outline btn-xs"
                    disabled={busyKeys.has('debugger_ini')}
                    onClick={() => void handleToggle('debugger_ini', false)}
                  >
                    {t('settings:maintenance.runtime_libraries.disable_debugger')}
                  </button>
                </div>
              )}

              {/* Update Info */}
              {activeLibUpdate && (
                <div className="flex flex-wrap items-center gap-2 rounded-lg border border-base-content/10 bg-base-200/30 px-3 py-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 font-mono text-base-content/80">
                    <span>{activeLibUpdate.installed_version ?? '?'}</span>
                    {activeLibUpdate.upstream_version && (
                      <>
                        <ArrowRight size={11} className="text-base-content/50" aria-hidden="true" />
                        <span>{activeLibUpdate.upstream_version}</span>
                      </>
                    )}
                  </span>
                  {activeLibUpdate.update_available ? (
                    <span className="badge badge-info badge-soft badge-xs">
                      {t('settings:maintenance.runtime_libraries.update_available')}
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-success">
                      <CheckCircle2 size={12} aria-hidden="true" />
                      {t('settings:maintenance.runtime_libraries.update_current', 'Up to date')}
                    </span>
                  )}
                </div>
              )}

              {/* Conflict Copies OR Full Paths */}
              {activeLibConflict ? (
                <div className="space-y-1.5">
                  <p className="text-[11px] font-medium text-base-content/65">
                    {t('settings:maintenance.runtime_libraries.copies_found', {
                      count:
                        activeLib.copies?.length ||
                        activeLib.core_paths.length + activeLib.mods_paths.length,
                      defaultValue: 'Copies found ({{count}})',
                    })}
                  </p>
                  <LibraryCopyList
                    copies={activeLib.copies ?? []}
                    fallbackModsPaths={activeLib.mods_paths}
                    shadowedInMods={activeLib.shadowed_in_mods}
                    busyKeys={busyKeys}
                    fullPath
                    onDisableCopy={(relPath) => void handleQuarantineCopy(relPath)}
                  />
                </div>
              ) : allFullPaths.length > 0 ? (
                <div className="space-y-1.5">
                  <p className="text-[11px] font-medium text-base-content/65">
                    {t('settings:maintenance.runtime_libraries.detected_paths', {
                      count: allFullPaths.length,
                      defaultValue: 'Detected paths ({{count}})',
                    })}
                  </p>
                  <div className="divide-y divide-base-content/10 overflow-hidden rounded-lg border border-base-content/10 bg-base-100/60">
                    {allFullPaths.map((entry) => (
                      <div key={entry.abs} className="space-y-0.5 px-3 py-2">
                        <span className="text-[11px] font-medium text-base-content/60">
                          {entry.location === 'core' ? 'Core' : 'Mods'}
                        </span>
                        <p className="break-all font-mono text-[11px] leading-relaxed text-base-content/85 select-all">
                          {entry.abs}
                        </p>
                      </div>
                    ))}
                  </div>
                </div>
              ) : (
                <div className="rounded-lg border border-dashed border-base-content/15 bg-base-200/25 px-3 py-3 text-[11px] text-base-content/60">
                  {t(
                    'settings:maintenance.runtime_libraries.not_installed_in',
                    'Not installed yet in',
                  )}{' '}
                  <span className="font-mono">{data.importer_root}</span>.
                </div>
              )}

              {/* Action Bar (strict hierarchy: max 1 primary) */}
              <div className="flex flex-wrap items-center gap-2 border-t border-base-content/10 pt-3">
                {activeLibIsManaged &&
                  (activeLib.source === 'missing' ||
                    activeLib.source === 'mods' ||
                    activeLibUpdate?.update_available) && (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs gap-1.5"
                      disabled={busyKeys.has(`install:${activeLib.id}`)}
                      onClick={() => void handleInstallManaged(activeLib.id)}
                    >
                      <Download size={12} aria-hidden="true" />
                      {activeLib.source === 'missing'
                        ? 'Install to BufferValues'
                        : t('settings:maintenance.runtime_libraries.install_update')}
                    </button>
                  )}

                {activeLibFolder && (
                  <button
                    type="button"
                    className="btn btn-outline btn-xs gap-1.5"
                    onClick={() => void handleOpenFolder(activeLibFolder)}
                  >
                    <FolderOpen size={12} aria-hidden="true" />
                    {t('settings:maintenance.mod_diagnostics.open_folder')}
                  </button>
                )}

                {activeLibIsManaged && (
                  <a
                    href={LEOTOOLS_RELEASES_URL}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="btn btn-ghost btn-xs gap-1 text-base-content/70"
                  >
                    <ExternalLink size={12} aria-hidden="true" />
                    {t('settings:maintenance.runtime_libraries.open_github', 'Open GitHub')}
                  </a>
                )}

                <button
                  type="button"
                  className="btn btn-ghost btn-xs ml-auto gap-1 text-base-content/65"
                  onClick={() => handleToggleIgnore(activeLib.id)}
                >
                  {activeLibIgnored ? (
                    <>
                      <Eye size={12} aria-hidden="true" />
                      {t('settings:diagnostics.actions.unignore')}
                    </>
                  ) : (
                    <>
                      <EyeOff size={12} aria-hidden="true" />
                      {t('settings:maintenance.runtime_libraries.ignore', 'Ignore')}
                    </>
                  )}
                </button>
              </div>

              {counts.issues === 0 && data.diagnostics.length === 0 && (
                <p className="inline-flex items-center gap-1.5 text-[11px] text-success">
                  <ShieldCheck size={13} aria-hidden="true" />
                  {t('settings:maintenance.runtime_libraries.healthy')}
                </p>
              )}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

export function RuntimeLibrariesInspectButton({
  gameId,
  isFetching,
  onInspect,
}: {
  gameId: string | null;
  isFetching: boolean;
  onInspect: () => void;
}) {
  const { t } = useTranslation(['settings']);
  return (
    <button
      type="button"
      className="btn btn-outline btn-sm shrink-0 gap-1.5 whitespace-nowrap"
      disabled={!gameId || isFetching}
      onClick={onInspect}
    >
      <RefreshCw size={14} aria-hidden="true" className={isFetching ? 'animate-spin' : undefined} />
      {t('settings:maintenance.runtime_libraries.inspect')}
    </button>
  );
}
