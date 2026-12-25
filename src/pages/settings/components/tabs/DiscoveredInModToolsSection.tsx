import { useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Eye, EyeOff, FolderSearch, Plus, RefreshCw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

function nextInModToolId(): string {
  return `inmod-${Date.now()}`;
}

export function DiscoveredInModToolsSection() {
  const { t } = useTranslation('settings');
  const queryClient = useQueryClient();
  const { settings } = useSettings();
  const addToast = useToastStore((state) => state.addToast);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [showBlacklisted, setShowBlacklisted] = useState(false);
  const [addingPath, setAddingPath] = useState<string | null>(null);

  const toolsQuery = useQuery({
    queryKey: ['in-mod-tools', activeGameId ?? null],
    queryFn: () => commands.discoverInModToolsCmd(activeGameId!),
    enabled: Boolean(activeGameId && typeof commands.discoverInModToolsCmd === 'function'),
    staleTime: 60_000,
  });

  const handleToggleBlacklist = async (exePath: string, blacklisted: boolean) => {
    if (!activeGameId) return;
    try {
      await commands.setInModToolBlacklistedCmd(activeGameId, exePath, blacklisted);
      await publishQueryInvalidations(queryClient, [['in-mod-tools', activeGameId]], 'active');
    } catch (error) {
      addToast('error', formatAppError(error));
    }
  };

  const handleAddToCustomTools = async (exePath: string, displayName: string) => {
    if (typeof commands.saveCustomTools !== 'function') return;
    const existing = settings?.external_tools?.custom_tools ?? [];
    const norm = exePath.replace(/\\/g, '/').toLowerCase();
    if (existing.some((tool) => tool.executable.replace(/\\/g, '/').toLowerCase() === norm)) {
      addToast(
        'info',
        t('integrations.in_mod_tools.already_added', 'Tool is already in Custom External Tools.'),
      );
      return;
    }
    setAddingPath(exePath);
    try {
      const next = [
        ...existing,
        {
          id: nextInModToolId(),
          name: displayName,
          executable: exePath,
          args: [],
          working_dir_template: null,
          scope: 'global' as const,
          run_as_admin: false,
          auto_reconcile_after_exit: false,
          kill_on_exit: false,
        },
      ];
      const updated = await commands.saveCustomTools(next);
      queryClient.setQueryData(['settings'], updated);
      addToast(
        'success',
        t('integrations.in_mod_tools.added_toast', {
          name: displayName,
          defaultValue: `Added "${displayName}" to Custom External Tools.`,
        }),
      );
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setAddingPath(null);
    }
  };

  if (!activeGameId || typeof commands.discoverInModToolsCmd !== 'function') {
    return null;
  }

  const allTools = Array.isArray(toolsQuery.data) ? toolsQuery.data : [];
  const visibleTools = showBlacklisted ? allTools : allTools.filter((item) => !item.is_blacklisted);

  return (
    <SettingsSection
      id="in-mod-tools-heading"
      title={t('integrations.in_mod_tools.title', 'In-Mod Utility Executables')}
      description={t(
        'integrations.in_mod_tools.description',
        'Automatically discovered .exe tools bundled inside your active game Mods folder.',
      )}
      action={
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            className="btn btn-ghost btn-xs"
            onClick={() => setShowBlacklisted((prev) => !prev)}
          >
            {showBlacklisted
              ? t('integrations.in_mod_tools.hide_hidden', 'Hide ignored')
              : t('integrations.in_mod_tools.show_hidden', 'Show ignored')}
          </button>
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1"
            disabled={toolsQuery.isFetching}
            onClick={() => void toolsQuery.refetch()}
          >
            <RefreshCw size={12} className={toolsQuery.isFetching ? 'animate-spin' : ''} />
            {t('integrations.in_mod_tools.rescan', 'Scan')}
          </button>
        </div>
      }
    >
      {visibleTools.length === 0 ? (
        <div className="flex items-center gap-2 text-xs text-base-content/55">
          <FolderSearch size={14} aria-hidden="true" />
          <span>
            {t(
              'integrations.in_mod_tools.empty',
              'No bundled .exe utility tools discovered in Mods folder.',
            )}
          </span>
        </div>
      ) : (
        <div className="space-y-1.5">
          {visibleTools.map((tool) => (
            <div
              key={tool.exe_path}
              className={`flex items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-200/40 px-3 py-2 text-xs ${
                tool.is_blacklisted ? 'opacity-55' : ''
              }`}
            >
              <div className="min-w-0">
                <div className="truncate font-medium">{tool.display_name}</div>
                <div className="truncate text-[11px] text-base-content/55" title={tool.exe_path}>
                  {tool.parent_mod_name ? `${tool.parent_mod_name} · ` : ''}
                  {tool.exe_path}
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                {typeof commands.saveCustomTools === 'function' && !tool.is_blacklisted && (
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs gap-1"
                    disabled={addingPath === tool.exe_path}
                    onClick={() => void handleAddToCustomTools(tool.exe_path, tool.display_name)}
                    title={t('integrations.in_mod_tools.add_tool', 'Add to Custom Tools')}
                  >
                    <Plus size={12} />
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-ghost btn-xs shrink-0 gap-1"
                  onClick={() => void handleToggleBlacklist(tool.exe_path, !tool.is_blacklisted)}
                  title={
                    tool.is_blacklisted
                      ? t('integrations.in_mod_tools.restore', 'Restore')
                      : t('integrations.in_mod_tools.ignore', 'Ignore')
                  }
                >
                  {tool.is_blacklisted ? <Eye size={13} /> : <EyeOff size={13} />}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </SettingsSection>
  );
}
