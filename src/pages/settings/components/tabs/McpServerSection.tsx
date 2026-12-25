import { useState } from 'react';
import {
  Activity,
  AlertTriangle,
  BookOpen,
  Check,
  Copy,
  RefreshCw,
  Server,
  Shield,
  ShieldAlert,
  Trash2,
  Wrench,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type McpSelfCheckResult,
  type McpSettings,
  type McpStatusDto,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

type ClientPreset = 'claude' | 'cursor' | 'codex';

interface McpServerSectionProps {
  status: McpStatusDto | undefined;
  isLoading?: boolean;
  isSaving?: boolean;
  onUpdateConfig: (next: McpSettings) => Promise<void>;
  onRefreshStatus: () => Promise<void>;
}

function toMcpSettings(status: McpStatusDto): McpSettings {
  return {
    enabled: status.enabled,
    allow_mutations: status.allow_mutations,
    allow_ini_mutations: status.allow_ini_mutations,
    startup_timeout_sec: status.startup_timeout_sec,
    tool_timeout_sec: status.tool_timeout_sec,
    custom_executable_path: status.custom_executable_path,
    custom_workspace_path: status.custom_workspace_path,
  };
}

export function McpServerSection({
  status,
  isLoading = false,
  isSaving = false,
  onUpdateConfig,
  onRefreshStatus,
}: McpServerSectionProps) {
  const { t } = useTranslation(['settings']);
  const [preset, setPreset] = useState<ClientPreset>('claude');
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [selfCheck, setSelfCheck] = useState<McpSelfCheckResult | null>(null);
  const [isChecking, setIsChecking] = useState(false);
  const [isClearingLog, setIsClearingLog] = useState(false);

  const [execDraft, setExecDraft] = useState<string | null>(null);
  const [workspaceDraft, setWorkspaceDraft] = useState<string | null>(null);
  const [needsClientRestart, setNeedsClientRestart] = useState(false);

  if (isLoading || !status) {
    return (
      <div className="py-6 text-center text-xs text-base-content/60">
        {t('settings:extensions.mcp.loading', 'Loading AI Assistant Bridge status…')}
      </div>
    );
  }

  const effectiveExec =
    (execDraft ?? status.custom_executable_path ?? '').trim() || status.detected_executable_path;
  const effectiveWorkspace = (workspaceDraft ?? status.custom_workspace_path ?? '').trim();
  const anyMutationEnabled = status.allow_mutations || status.allow_ini_mutations;
  const usesMainBinary = !/emmm-mcp(\.exe)?$/i.test(effectiveExec);
  const stdioFlag = usesMainBinary ? '--mcp-stdio' : '--stdio';
  const selfCheckFlag = usesMainBinary ? '--mcp-self-check' : '--self-check';

  const args = effectiveWorkspace ? [stdioFlag, '--workspace', effectiveWorkspace] : [stdioFlag];
  if (anyMutationEnabled) {
    args.push('--allow-mutations');
  }

  const jsonSnippet = JSON.stringify(
    {
      mcpServers: {
        emmm: {
          command: effectiveExec,
          args,
        },
      },
    },
    null,
    2,
  );

  const tomlArgs = args.map((item) => `'${item.replace(/'/g, "''")}'`).join(', ');
  const tomlSnippet = [
    '[mcp_servers.emmm]',
    `command = '${effectiveExec.replace(/'/g, "''")}'`,
    `args = [${tomlArgs}]`,
    `startup_timeout_sec = ${status.startup_timeout_sec}`,
    `tool_timeout_sec = ${status.tool_timeout_sec}`,
  ].join('\n');

  const activeSnippet = preset === 'codex' ? tomlSnippet : jsonSnippet;
  const presetConfigPath =
    preset === 'claude'
      ? '%APPDATA%\\Claude\\claude_desktop_config.json'
      : preset === 'cursor'
        ? '%USERPROFILE%\\.cursor\\mcp.json'
        : '%USERPROFILE%\\.codex\\config.toml';
  const selfCheckCommand = effectiveWorkspace
    ? `"${effectiveExec}" ${selfCheckFlag} --workspace "${effectiveWorkspace}"`
    : `"${effectiveExec}" ${selfCheckFlag}`;

  const handleCopy = async (key: string, text: string, message?: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      toast.success(
        message ?? t('settings:extensions.mcp.copy_success', 'MCP setup config copied.'),
      );
      setTimeout(() => setCopiedKey((prev) => (prev === key ? null : prev)), 2000);
    } catch {
      toast.error(
        t('settings:extensions.mcp.copy_error', 'Could not copy setup config to clipboard.'),
      );
    }
  };

  const patchConfig = async (partial: Partial<McpSettings>) => {
    await onUpdateConfig({
      ...toMcpSettings(status),
      ...partial,
    });
    if (
      'allow_mutations' in partial ||
      'allow_ini_mutations' in partial ||
      'custom_executable_path' in partial ||
      'custom_workspace_path' in partial
    ) {
      setNeedsClientRestart(true);
    }
  };

  const handleSavePaths = async () => {
    await patchConfig({
      custom_executable_path: (execDraft ?? status.custom_executable_path ?? '').trim() || null,
      custom_workspace_path: (workspaceDraft ?? status.custom_workspace_path ?? '').trim() || null,
    });
    setExecDraft(null);
    setWorkspaceDraft(null);
  };

  const handleSelfCheck = async () => {
    setIsChecking(true);
    try {
      const result = await commands.runMcpSelfCheck();
      setSelfCheck(result);
      await onRefreshStatus();
      if (result.ok) {
        toast.success(result.message);
      } else {
        toast.warning(result.message);
      }
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsChecking(false);
    }
  };

  const handleClearLog = async () => {
    setIsClearingLog(true);
    try {
      await commands.clearMcpAuditLog();
      await onRefreshStatus();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsClearingLog(false);
    }
  };

  const activeToolCount = status.exposed_tools.filter((tool) => tool.enabled).length;
  const statusBadgeClass = status.bridge_running
    ? 'badge-success'
    : status.enabled
      ? 'badge-warning'
      : 'badge-ghost';
  const statusBadgeLabel = status.bridge_running
    ? t('settings:extensions.mcp.status_connected', 'Bridge Active')
    : status.enabled
      ? t('settings:extensions.mcp.status_on', 'Enabled')
      : t('settings:extensions.mcp.status_off', 'Off');

  return (
    <div className="space-y-4">
      <div className="flex items-start justify-between gap-3 rounded-xl border border-base-content/10 bg-base-200/35 p-4">
        <div className="space-y-1">
          <h4 className="flex items-center gap-2 text-sm font-semibold text-base-content">
            <Server size={16} className="text-primary" aria-hidden="true" />
            {t('settings:extensions.mcp.title', 'AI Assistant Bridge (MCP)')}
          </h4>
          <p className="text-xs leading-relaxed text-base-content/65">
            {t(
              'settings:extensions.mcp.desc',
              'Expose a local Model Context Protocol (MCP) server for AI assistants like Claude Desktop, Cursor, and Codex. Nothing is sent over the internet.',
            )}
          </p>
        </div>
        <span className={`badge badge-sm shrink-0 ${statusBadgeClass}`}>{statusBadgeLabel}</span>
      </div>

      {!status.executable_exists && !status.custom_executable_path && (
        <div className="flex items-start gap-2.5 rounded-lg border border-warning/30 bg-warning/10 p-3 text-xs text-warning">
          <AlertTriangle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
          <div className="space-y-0.5">
            <p className="font-medium">
              {usesMainBinary
                ? t(
                    'settings:extensions.mcp.main_binary_missing_title',
                    'EMMM executable not found at detected path',
                  )
                : t(
                    'settings:extensions.mcp.binary_missing_title',
                    'emmm-mcp binary not found next to EMMM',
                  )}
            </p>
            <p className="opacity-85">
              {usesMainBinary
                ? t(
                    'settings:extensions.mcp.main_binary_missing_desc',
                    'Set a custom executable path in Advanced setup before connecting external AI clients.',
                  )
                : t(
                    'settings:extensions.mcp.binary_missing_desc',
                    'Build or bundle emmm-mcp.exe alongside emmm.exe before connecting external AI clients.',
                  )}
            </p>
          </div>
        </div>
      )}

      {needsClientRestart && (
        <div className="flex items-start gap-2.5 rounded-lg border border-info/30 bg-info/10 p-3 text-xs text-info">
          <AlertTriangle size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
          <div className="space-y-0.5">
            <p className="font-medium">
              {t('settings:extensions.mcp.restart_notice_title', 'MCP launch flags updated')}
            </p>
            <p className="opacity-85">
              {t(
                'settings:extensions.mcp.restart_notice_desc',
                'Re-copy the setup config above and restart your AI client so updated permission or path flags take effect.',
              )}
            </p>
          </div>
        </div>
      )}

      <label className="flex cursor-pointer items-center justify-between gap-3 rounded-lg border border-base-300 p-3.5">
        <span className="text-xs leading-5">
          <span className="block font-medium text-base-content">
            {t('settings:extensions.mcp.allow_connect_title', 'Allow AI assistants to connect')}
          </span>
          <span className="block text-base-content/60">
            {t(
              'settings:extensions.mcp.allow_connect_desc',
              'Safe read-only access by default. Enables the local Named Pipe bridge while EMMM is running.',
            )}
          </span>
        </span>
        <input
          type="checkbox"
          className="toggle toggle-primary toggle-sm shrink-0"
          checked={status.enabled}
          disabled={isSaving}
          onChange={(event) => void patchConfig({ enabled: event.target.checked })}
        />
      </label>

      <div className="space-y-2.5 rounded-xl border border-base-content/10 bg-base-200/20 p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-xs font-medium text-base-content/75">
            {t('settings:extensions.mcp.client_preset_label', 'Client config preset')}
          </span>
          <div className="join">
            {(
              [
                ['claude', t('settings:extensions.mcp.preset_claude', 'Claude Desktop')],
                ['cursor', t('settings:extensions.mcp.preset_cursor', 'Cursor / Antigravity')],
                ['codex', t('settings:extensions.mcp.preset_codex', 'Codex (TOML)')],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`btn btn-xs join-item ${preset === id ? 'btn-primary' : 'btn-ghost'}`}
                onClick={() => setPreset(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            className="btn btn-primary btn-sm gap-1.5"
            onClick={() => void handleCopy(preset, activeSnippet)}
          >
            {copiedKey === preset ? <Check size={14} /> : <Copy size={14} />}
            {copiedKey === preset
              ? t('settings:extensions.mcp.copied', 'Copied!')
              : preset === 'codex'
                ? t('settings:extensions.mcp.copy_toml', 'Copy TOML (Codex / CLI)')
                : t('settings:extensions.mcp.copy_json', 'Copy Setup Config (JSON)')}
          </button>
          <button
            type="button"
            className="btn btn-outline btn-sm gap-1.5"
            disabled={isChecking}
            onClick={() => void handleSelfCheck()}
          >
            <RefreshCw size={13} className={isChecking ? 'animate-spin' : ''} aria-hidden="true" />
            {isChecking
              ? t('settings:extensions.mcp.testing', 'Checking…')
              : t('settings:extensions.mcp.test_server', 'Self-Check')}
          </button>
          <span className="text-xs text-base-content/55">
            {t(
              'settings:extensions.mcp.copy_hint',
              "Paste into your AI client's MCP configuration to connect.",
            )}
          </span>
        </div>

        <details className="pt-1">
          <summary className="cursor-pointer select-none text-[11px] font-medium text-base-content/65">
            {t('settings:extensions.mcp.preview_snippet', 'Show config preview')}
          </summary>
          <pre className="mt-2 max-h-40 overflow-auto rounded-lg border border-base-content/10 bg-base-100 p-2.5 font-mono text-[11px] text-base-content/85">
            {activeSnippet}
          </pre>
        </details>
      </div>

      <details className="rounded-xl border border-base-content/10 bg-base-200/20 p-3" open>
        <summary className="flex cursor-pointer select-none items-center gap-1.5 text-xs font-medium text-base-content/80">
          <BookOpen size={13} aria-hidden="true" />
          {t('settings:extensions.mcp.guide_title', 'Setup guide')}
        </summary>
        <ol className="mt-2.5 list-decimal space-y-2 pl-5 text-xs leading-relaxed text-base-content/75">
          <li>
            <span>
              {t('settings:extensions.mcp.guide_step_1', 'Open your client config file:')}
            </span>
            <div className="mt-1 flex flex-wrap items-center gap-1.5">
              <code className="rounded border border-base-content/10 bg-base-100 px-2 py-0.5 font-mono text-[11px] text-base-content">
                {presetConfigPath}
              </code>
              <button
                type="button"
                className="btn btn-ghost btn-xs gap-1"
                onClick={() =>
                  void handleCopy(
                    'config-path',
                    presetConfigPath,
                    t('settings:extensions.mcp.guide_path_copied', 'Config file path copied.'),
                  )
                }
              >
                {copiedKey === 'config-path' ? <Check size={11} /> : <Copy size={11} />}
                {t('settings:extensions.mcp.guide_copy_path', 'Copy path')}
              </button>
            </div>
          </li>
          <li>
            {t(
              'settings:extensions.mcp.guide_step_2',
              'Copy the setup config above and merge it into that file (create it if it does not exist).',
            )}
          </li>
          <li>
            {preset === 'codex'
              ? t(
                  'settings:extensions.mcp.guide_step_3_codex',
                  'Save the file and restart Codex CLI so it loads the emmm MCP server.',
                )
              : preset === 'cursor'
                ? t(
                    'settings:extensions.mcp.guide_step_3_cursor',
                    'Save the file and reload Cursor / Antigravity window to connect.',
                  )
                : t(
                    'settings:extensions.mcp.guide_step_3_claude',
                    'Save the file and restart Claude Desktop completely (quit from system tray too).',
                  )}
          </li>
        </ol>
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-100/70 px-2.5 py-2 text-[11px]">
          <div className="min-w-0">
            <span className="block font-medium text-base-content/80">
              {t('settings:extensions.mcp.guide_verify_label', 'Quick terminal check')}
            </span>
            <code className="block truncate font-mono text-base-content/70">
              {selfCheckCommand}
            </code>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-xs shrink-0 gap-1"
            onClick={() =>
              void handleCopy(
                'self-check-cmd',
                selfCheckCommand,
                t('settings:extensions.mcp.guide_cmd_copied', 'Verification command copied.'),
              )
            }
          >
            {copiedKey === 'self-check-cmd' ? <Check size={11} /> : <Copy size={11} />}
            {t('settings:extensions.mcp.guide_copy_cmd', 'Copy command')}
          </button>
        </div>
        <p className="mt-2 text-[11px] text-base-content/60">
          {t(
            'settings:extensions.mcp.guide_troubleshoot',
            'Read-only tools work even when EMMM is closed. Keep EMMM open with the bridge enabled for guarded mutations.',
          )}
        </p>
      </details>

      {selfCheck && (
        <div
          className={`rounded-lg border px-3 py-2 text-xs ${
            selfCheck.ok
              ? 'border-success/30 bg-success/10 text-success'
              : 'border-warning/30 bg-warning/10 text-warning'
          }`}
        >
          {selfCheck.message}
        </div>
      )}

      <details className="rounded-xl border border-base-content/10 bg-base-200/20 p-3">
        <summary className="flex cursor-pointer select-none items-center justify-between text-xs font-medium text-base-content/80">
          <span className="flex items-center gap-1.5">
            <Wrench size={13} aria-hidden="true" />
            {t('settings:extensions.mcp.tools_title', 'Exposed Tools')}
          </span>
          <span className="badge badge-xs badge-ghost">
            {t('settings:extensions.mcp.tools_count', {
              enabled: activeToolCount,
              total: status.exposed_tools.length,
              defaultValue: `${activeToolCount} / ${status.exposed_tools.length} active`,
            })}
          </span>
        </summary>
        <div className="mt-3 grid max-h-64 grid-cols-1 gap-2 overflow-y-auto sm:grid-cols-2">
          {status.exposed_tools.map((tool) => (
            <div
              key={tool.name}
              className={`rounded-lg border p-2.5 text-xs ${
                tool.enabled
                  ? 'border-base-content/10 bg-base-100/70'
                  : 'border-base-content/5 bg-base-200/30 opacity-55'
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <code className="truncate font-mono text-[11px] font-semibold text-base-content">
                  {tool.name}
                </code>
                <span
                  className={`badge badge-xs shrink-0 gap-1 ${
                    tool.safety === 'read_only' ? 'badge-ghost' : 'badge-warning badge-soft'
                  }`}
                >
                  {tool.safety === 'read_only' ? (
                    <Shield size={10} aria-hidden="true" />
                  ) : (
                    <ShieldAlert size={10} aria-hidden="true" />
                  )}
                  {tool.safety === 'read_only'
                    ? t('settings:extensions.mcp.badge_readonly', 'Read-only')
                    : tool.scope === 'ini_cleanup'
                      ? t('settings:extensions.mcp.badge_ini_cleanup', 'INI Cleanup')
                      : t('settings:extensions.mcp.badge_mutation', 'Mutation')}
                </span>
              </div>
              <p className="mt-1 line-clamp-2 text-[11px] text-base-content/65">
                {tool.description}
              </p>
            </div>
          ))}
        </div>
      </details>

      <details className="rounded-xl border border-base-content/10 bg-base-200/20 p-3">
        <summary className="flex cursor-pointer select-none items-center justify-between text-xs font-medium text-base-content/80">
          <span className="flex items-center gap-1.5">
            <Activity size={13} aria-hidden="true" />
            {t('settings:extensions.mcp.activity_title', 'Recent AI Activity')}
          </span>
          <span className="badge badge-xs badge-ghost">{status.recent_activity.length}</span>
        </summary>
        <div className="mt-3 space-y-2">
          {status.recent_activity.length === 0 ? (
            <p className="text-xs text-base-content/55">
              {t(
                'settings:extensions.mcp.activity_empty',
                'No MCP tool calls recorded in this session.',
              )}
            </p>
          ) : (
            <>
              <div className="flex justify-end">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1"
                  disabled={isClearingLog}
                  onClick={() => void handleClearLog()}
                >
                  <Trash2 size={12} aria-hidden="true" />
                  {t('settings:extensions.mcp.activity_clear', 'Clear')}
                </button>
              </div>
              <div className="max-h-48 space-y-1.5 overflow-y-auto">
                {status.recent_activity.map((entry) => (
                  <div
                    key={entry.id}
                    className="flex items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-100/60 px-2.5 py-1.5 text-[11px]"
                  >
                    <div className="min-w-0">
                      <span className="font-mono font-semibold text-base-content">
                        {entry.tool_name}
                      </span>
                      {entry.target && (
                        <span className="ml-1.5 truncate text-base-content/60">{entry.target}</span>
                      )}
                      <p className="truncate text-base-content/55">{entry.message}</p>
                    </div>
                    <span
                      className={`badge badge-xs shrink-0 ${
                        entry.status === 'ok'
                          ? 'badge-success'
                          : entry.status === 'denied'
                            ? 'badge-warning'
                            : 'badge-error'
                      }`}
                    >
                      {entry.status}
                    </span>
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      </details>

      <details className="rounded-xl border border-base-content/10 bg-base-200/20 p-3">
        <summary className="cursor-pointer select-none text-xs font-medium text-base-content/75">
          {t('settings:extensions.mcp.advanced_title', 'Advanced setup')}
        </summary>
        <div className="mt-3 space-y-3">
          <label className="flex cursor-pointer items-start gap-3 rounded-lg border border-base-300 p-3">
            <input
              type="checkbox"
              className="checkbox checkbox-sm mt-0.5"
              checked={status.allow_mutations}
              disabled={isSaving}
              onChange={(event) => void patchConfig({ allow_mutations: event.target.checked })}
            />
            <span className="text-xs leading-5">
              <span className="block font-medium text-base-content">
                {t('settings:extensions.mcp.allow_mutations_title', 'Allow guarded mutations')}
              </span>
              <span className="block text-base-content/60">
                {t(
                  'settings:extensions.mcp.allow_mutations_desc',
                  "Lets connected assistants toggle mods, apply collections, toggle Safe Mode, create checkpoints, and edit metadata via EMMM's MutationCoordinator (also requires --allow-mutations).",
                )}
              </span>
            </span>
          </label>

          <label className="flex cursor-pointer items-start gap-3 rounded-lg border border-base-300 p-3">
            <input
              type="checkbox"
              className="checkbox checkbox-sm mt-0.5"
              checked={status.allow_ini_mutations}
              disabled={isSaving}
              onChange={(event) => void patchConfig({ allow_ini_mutations: event.target.checked })}
            />
            <span className="text-xs leading-5">
              <span className="block font-medium text-base-content">
                {t(
                  'settings:extensions.mcp.allow_ini_mutations_title',
                  'Allow INI cleanup mutations',
                )}
              </span>
              <span className="block text-base-content/60">
                {t(
                  'settings:extensions.mcp.allow_ini_mutations_desc',
                  'Lets connected assistants prune empty/no-op [Key*] INI sections (always creates .ini.noop-bak backups; also requires --allow-mutations).',
                )}
              </span>
            </span>
          </label>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="form-control gap-1">
              <span className="text-xs font-medium text-base-content/75">
                {t('settings:extensions.mcp.custom_executable', 'Custom executable path')}
              </span>
              <input
                type="text"
                className="input input-sm input-bordered font-mono text-xs"
                value={execDraft ?? status.custom_executable_path ?? ''}
                placeholder={status.detected_executable_path}
                onChange={(event) => setExecDraft(event.target.value)}
              />
            </label>
            <label className="form-control gap-1">
              <span className="text-xs font-medium text-base-content/75">
                {t('settings:extensions.mcp.custom_workspace', 'Custom app data folder')}
              </span>
              <input
                type="text"
                className="input input-sm input-bordered font-mono text-xs"
                value={workspaceDraft ?? status.custom_workspace_path ?? ''}
                placeholder={t('settings:extensions.mcp.detected_placeholder', 'Auto-detected')}
                onChange={(event) => setWorkspaceDraft(event.target.value)}
              />
            </label>
          </div>

          {(execDraft !== null || workspaceDraft !== null) && (
            <div className="flex justify-end">
              <button
                type="button"
                className="btn btn-primary btn-xs"
                disabled={isSaving}
                onClick={() => void handleSavePaths()}
              >
                {t('settings:extensions.mcp.save_advanced', 'Save Paths')}
              </button>
            </div>
          )}
        </div>
      </details>
    </div>
  );
}
