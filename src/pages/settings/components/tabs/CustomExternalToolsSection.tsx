import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { Pencil, Plus, ShieldAlert, Terminal, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import type { CustomToolDefinition, CustomToolScope } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

function slugifyId(name: string): string {
  const base = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 28);
  return `tool-${base || 'custom'}-${Date.now().toString(36).slice(-4)}`;
}

interface CustomExternalToolsSectionProps {
  defaultFormOpen?: boolean;
  hideHeader?: boolean;
}

export function CustomExternalToolsSection({
  defaultFormOpen = false,
  hideHeader = false,
}: CustomExternalToolsSectionProps = {}) {
  const { t } = useTranslation('settings');
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const { settings } = useSettings();
  const tools = settings?.external_tools?.custom_tools ?? [];

  const [editingId, setEditingId] = useState<string | null>(null);
  const [formOpen, setFormOpen] = useState(defaultFormOpen);
  const [name, setName] = useState('');
  const [executable, setExecutable] = useState('');
  const [argsText, setArgsText] = useState('{{ModPath}}');
  const [workingDirTemplate, setWorkingDirTemplate] = useState('');
  const [scope, setScope] = useState<CustomToolScope>('mod');
  const [runAsAdmin, setRunAsAdmin] = useState(false);
  const [autoReconcile, setAutoReconcile] = useState(true);
  const [killOnExit, setKillOnExit] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [pendingAdminTool, setPendingAdminTool] = useState<CustomToolDefinition[] | null>(null);

  const resetForm = () => {
    setEditingId(null);
    setFormOpen(false);
    setName('');
    setExecutable('');
    setArgsText('{{ModPath}}');
    setWorkingDirTemplate('');
    setScope('mod');
    setRunAsAdmin(false);
    setAutoReconcile(true);
    setKillOnExit(false);
  };

  const persistTools = async (nextTools: CustomToolDefinition[]) => {
    setIsSaving(true);
    try {
      const updated = await commands.saveCustomTools(nextTools);
      queryClient.setQueryData(['settings'], updated);
      addToast('success', t('integrations.custom_tools.saved', 'Custom tools saved.'));
      resetForm();
    } catch (error) {
      addToast(
        'error',
        t('integrations.custom_tools.save_failed', {
          error: formatAppError(error),
          defaultValue: `Failed to save custom tools: ${formatAppError(error)}`,
        }),
      );
    } finally {
      setIsSaving(false);
    }
  };

  const handleBrowseExecutable = async () => {
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: 'Executable', extensions: ['exe', 'bat', 'cmd', 'ps1'] }],
      });
      if (typeof selected === 'string') {
        setExecutable(selected);
      }
    } catch (error) {
      addToast('error', formatAppError(error));
    }
  };

  const handleEditTool = (tool: CustomToolDefinition) => {
    setEditingId(tool.id);
    setFormOpen(true);
    setName(tool.name);
    setExecutable(tool.executable);
    setArgsText((tool.args ?? []).join('\n'));
    setWorkingDirTemplate(tool.working_dir_template ?? '');
    setScope(tool.scope ?? 'mod');
    setRunAsAdmin(tool.run_as_admin ?? false);
    setAutoReconcile(tool.auto_reconcile_after_exit ?? false);
    setKillOnExit(tool.kill_on_exit ?? false);
  };

  const handleSubmitTool = async () => {
    const trimmedName = name.trim();
    const trimmedExe = executable.trim();
    if (!trimmedName || !trimmedExe) return;
    const args = argsText
      .split('\n')
      .map((line) => line.trim())
      .filter(Boolean);
    const trimmedWorkingDir = workingDirTemplate.trim();
    const nextEntry: CustomToolDefinition = {
      id: editingId ?? slugifyId(trimmedName),
      name: trimmedName,
      executable: trimmedExe,
      args,
      working_dir_template: trimmedWorkingDir || null,
      scope,
      run_as_admin: runAsAdmin,
      auto_reconcile_after_exit: autoReconcile,
      kill_on_exit: killOnExit,
    };
    const nextTools = editingId
      ? tools.map((tool) => (tool.id === editingId ? nextEntry : tool))
      : [...tools, nextEntry];

    if (runAsAdmin) {
      setPendingAdminTool(nextTools);
      return;
    }
    await persistTools(nextTools);
  };

  const handleRemoveTool = async (id: string) => {
    if (editingId === id) {
      resetForm();
    }
    await persistTools(tools.filter((tool) => tool.id !== id));
  };

  const formContent = (
    <>
      <p className="mb-3 max-w-2xl text-xs leading-5 text-base-content/65">
        {t(
          'integrations.custom_tools.description',
          'Configure external tools runnable from mod context menus. Supported placeholders: {{ModPath}}, {{ObjectPath}}, {{ModsRoot}}, {{GameInstancePath}}, {{GameExe}}.',
        )}
      </p>

      {tools.length > 0 && (
        <ul className="mb-4 space-y-2">
          {tools.map((tool) => (
            <li
              key={tool.id}
              className="flex items-start justify-between gap-3 rounded-lg border border-base-content/10 bg-base-200/40 px-3 py-2 text-xs"
            >
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Terminal size={13} className="text-primary shrink-0" aria-hidden="true" />
                  <span className="font-semibold text-base-content">{tool.name}</span>
                  <span className="badge badge-xs badge-ghost uppercase">{tool.scope}</span>
                  {tool.auto_reconcile_after_exit && (
                    <span className="badge badge-xs badge-outline">
                      {t('integrations.custom_tools.auto_reconcile', 'Auto-reconcile')}
                    </span>
                  )}
                  {tool.kill_on_exit && (
                    <span className="badge badge-xs badge-outline">
                      {t('integrations.custom_tools.kill_on_exit', 'Kill on exit')}
                    </span>
                  )}
                  {tool.run_as_admin && (
                    <span className="badge badge-xs badge-warning badge-outline gap-1">
                      <ShieldAlert size={10} aria-hidden="true" />
                      {t('integrations.custom_tools.admin_badge', 'Admin')}
                    </span>
                  )}
                </div>
                <p className="mt-0.5 truncate font-mono text-[11px] text-base-content/60">
                  {tool.executable}
                </p>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square"
                  disabled={isSaving}
                  aria-label={t('integrations.custom_tools.edit', 'Edit tool')}
                  onClick={() => handleEditTool(tool)}
                >
                  <Pencil size={13} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square text-error hover:bg-error/10"
                  disabled={isSaving}
                  aria-label={t('integrations.custom_tools.remove', 'Remove tool')}
                  onClick={() => void handleRemoveTool(tool.id)}
                >
                  <Trash2 size={14} aria-hidden="true" />
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}

      {!formOpen ? (
        <button
          type="button"
          className="btn btn-outline btn-xs gap-1.5"
          onClick={() => setFormOpen(true)}
        >
          <Plus size={13} aria-hidden="true" />
          <span>{t('integrations.custom_tools.add_custom', 'Add custom tool')}</span>
        </button>
      ) : (
        <div className="grid grid-cols-1 gap-2 rounded-lg border border-base-content/10 p-3 sm:grid-cols-2">
          <input
            type="text"
            className="input input-bordered input-xs"
            placeholder={t('integrations.custom_tools.name_placeholder', 'Tool name (e.g. ORFix)')}
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
          <select
            className="select select-bordered select-xs"
            value={scope}
            onChange={(event) => setScope(event.target.value as CustomToolScope)}
            aria-label={t('integrations.custom_tools.scope_label', 'Tool scope')}
          >
            <option value="mod">{t('integrations.custom_tools.scope_mod', 'Mod folder')}</option>
            <option value="object">
              {t('integrations.custom_tools.scope_object', 'Object folder')}
            </option>
            <option value="global">{t('integrations.custom_tools.scope_global', 'Global')}</option>
          </select>
          <div className="flex items-center gap-1.5 sm:col-span-2">
            <input
              type="text"
              className="input input-bordered input-xs flex-1 cursor-pointer font-mono"
              placeholder={t(
                'integrations.custom_tools.exe_placeholder',
                'Absolute executable path',
              )}
              title="Click to browse executable"
              value={executable}
              onClick={() => {
                if (!executable) void handleBrowseExecutable();
              }}
              onChange={(event) => setExecutable(event.target.value)}
            />
            <button
              type="button"
              className="btn btn-outline btn-xs"
              onClick={() => void handleBrowseExecutable()}
            >
              {t('integrations.custom_tools.browse', 'Browse…')}
            </button>
          </div>
          <input
            type="text"
            className="input input-bordered input-xs font-mono sm:col-span-2"
            placeholder={t(
              'integrations.custom_tools.working_dir_placeholder',
              'Optional working directory template (e.g. {{ModsRoot}})',
            )}
            value={workingDirTemplate}
            onChange={(event) => setWorkingDirTemplate(event.target.value)}
          />
          <textarea
            className="textarea textarea-bordered textarea-xs font-mono sm:col-span-2"
            rows={2}
            placeholder={t(
              'integrations.custom_tools.args_placeholder',
              'One argument per line (e.g. {{ModPath}})',
            )}
            value={argsText}
            onChange={(event) => setArgsText(event.target.value)}
          />
          <div className="flex flex-wrap items-center gap-3 text-xs sm:col-span-2">
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={autoReconcile}
                onChange={(event) => setAutoReconcile(event.target.checked)}
              />
              <span>{t('integrations.custom_tools.auto_reconcile', 'Auto-reconcile')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={killOnExit}
                onChange={(event) => setKillOnExit(event.target.checked)}
              />
              <span>{t('integrations.custom_tools.kill_on_exit', 'Kill on exit')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runAsAdmin}
                onChange={(event) => setRunAsAdmin(event.target.checked)}
              />
              <span>{t('integrations.custom_tools.run_as_admin', 'Run as admin')}</span>
            </label>
            <div className="ml-auto flex items-center gap-1.5">
              <button
                type="button"
                className="btn btn-ghost btn-xs"
                disabled={isSaving}
                onClick={resetForm}
              >
                {t('integrations.custom_tools.cancel_edit', 'Cancel')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-xs gap-1"
                disabled={isSaving || !name.trim() || !executable.trim()}
                onClick={() => void handleSubmitTool()}
              >
                <Plus size={13} aria-hidden="true" />
                {editingId
                  ? t('integrations.custom_tools.save_edit', 'Save changes')
                  : t('integrations.custom_tools.add', 'Add tool')}
              </button>
            </div>
          </div>
        </div>
      )}

      {pendingAdminTool && (
        <dialog
          open
          className="modal modal-open bg-overlay-mask backdrop-blur-sm"
          aria-modal="true"
          onCancel={() => setPendingAdminTool(null)}
        >
          <section className="modal-box max-w-md border border-base-content/10 bg-base-100">
            <h3 className="flex items-center gap-2 text-base font-semibold text-warning">
              <ShieldAlert size={18} aria-hidden="true" />
              {t('integrations.custom_tools.admin_confirm_title', 'Allow elevated execution?')}
            </h3>
            <p className="mt-3 text-sm leading-6 text-base-content/75">
              {t(
                'integrations.custom_tools.admin_confirm_body',
                'This tool requests Administrator privileges (UAC prompt) when launched. Only enable this for executables you explicitly trust.',
              )}
            </p>
            <div className="modal-action">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => setPendingAdminTool(null)}
              >
                {t('integrations.custom_tools.cancel_edit', 'Cancel')}
              </button>
              <button
                type="button"
                className="btn btn-warning btn-sm"
                onClick={() => {
                  const next = pendingAdminTool;
                  setPendingAdminTool(null);
                  void persistTools(next);
                }}
              >
                {t('integrations.custom_tools.admin_confirm_save', 'Trust & Save')}
              </button>
            </div>
          </section>
          <form method="dialog" className="modal-backdrop" aria-hidden="true">
            <button type="button" onClick={() => setPendingAdminTool(null)}>
              {t('integrations.custom_tools.cancel_edit', 'Cancel')}
            </button>
          </form>
        </dialog>
      )}
    </>
  );

  if (hideHeader) {
    return <div>{formContent}</div>;
  }

  return (
    <SettingsSection
      id="custom-tools-heading"
      title={t('integrations.custom_tools.title', 'Custom External Tools')}
    >
      {formContent}
    </SettingsSection>
  );
}
