import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Box, Database, Plus, Server, Settings2, Sparkles, Terminal, X } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands, type McpSettings } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import AITab from './AITab';
import CatalogTab from './CatalogTab';
import { CustomExternalToolsSection } from './CustomExternalToolsSection';
import { DiscoveredInModToolsSection } from './DiscoveredInModToolsSection';
import IntegrationsTab from './IntegrationsTab';
import { McpServerSection } from './McpServerSection';

type DetailModalId = 'face3d' | 'catalog' | 'ai' | 'mcp' | 'tools' | null;

interface ExtensionCardProps {
  icon: ReactNode;
  title: string;
  category: string;
  description: string;
  enabled?: boolean;
  toggleDisabled?: boolean;
  onToggle?: (next: boolean) => void;
  onOpenSettings: () => void;
  statusLabel?: string;
}

function ExtensionCard({
  icon,
  title,
  category,
  description,
  enabled,
  toggleDisabled = false,
  onToggle,
  onOpenSettings,
  statusLabel,
}: ExtensionCardProps) {
  const { t } = useTranslation(['settings']);
  return (
    <article className="flex flex-col justify-between gap-4 rounded-xl border border-base-content/10 bg-base-200/35 p-4 transition-colors hover:border-base-content/20 hover:bg-base-200/55">
      <div className="space-y-2.5">
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-base-content/8 text-primary">
              {icon}
            </span>
            <div className="min-w-0">
              <h3 className="truncate text-sm font-semibold text-base-content">{title}</h3>
              <span className="badge badge-xs badge-ghost mt-0.5 font-medium text-base-content/65">
                {category}
              </span>
            </div>
          </div>
          {statusLabel && (
            <span className="badge badge-xs badge-soft badge-neutral shrink-0">{statusLabel}</span>
          )}
        </div>
        <p className="text-xs leading-relaxed text-base-content/65">{description}</p>
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-base-content/8 pt-3">
        <button
          type="button"
          className="btn btn-ghost btn-xs gap-1.5 text-base-content/75 hover:text-base-content"
          aria-label={`${title} settings`}
          onClick={onOpenSettings}
        >
          <Settings2 size={13} aria-hidden="true" />
          {t('settings:extensions.card_settings', 'Settings')}
        </button>

        {typeof enabled === 'boolean' && onToggle && (
          <input
            type="checkbox"
            className="toggle toggle-primary toggle-sm"
            aria-label={`Toggle ${title}`}
            checked={enabled}
            disabled={toggleDisabled}
            onChange={(event) => onToggle(event.target.checked)}
          />
        )}
      </div>
    </article>
  );
}

export default function ExtensionsTab() {
  const { t } = useTranslation(['settings', 'common']);
  const queryClient = useQueryClient();
  const { settings, setMod3dBaseAssetsConfig, updateAiConfig } = useSettings();
  const [detailModal, setDetailModal] = useState<DetailModalId>(null);

  const mcpStatusQuery = useQuery({
    queryKey: ['mcp', 'status'],
    queryFn: () => commands.getMcpStatus(),
    refetchInterval: detailModal === 'mcp' ? 3000 : false,
  });

  const updateMcpMutation = useMutation({
    mutationFn: (next: McpSettings) => commands.updateMcpConfig(next),
    onSuccess: (updated) => {
      queryClient.setQueryData(['mcp', 'status'], updated);
    },
    onError: (error) => {
      toast.error(formatAppError(error));
    },
  });

  const handleMcpConfigUpdate = async (next: McpSettings) => {
    await updateMcpMutation.mutateAsync(next);
  };

  const handleToggleMcp = (nextEnabled: boolean) => {
    const current = mcpStatusQuery.data;
    if (!current) {
      return;
    }
    void updateMcpMutation.mutateAsync({
      enabled: nextEnabled,
      allow_mutations: current.allow_mutations,
      allow_ini_mutations: current.allow_ini_mutations,
      startup_timeout_sec: current.startup_timeout_sec,
      tool_timeout_sec: current.tool_timeout_sec,
      custom_executable_path: current.custom_executable_path,
      custom_workspace_path: current.custom_workspace_path,
    });
  };

  const autoDownload3d = settings?.external_tools?.mod_3d_auto_download_base_assets ?? false;
  const baseAssetsDir = settings?.external_tools?.mod_3d_base_assets_dir ?? null;
  const aiEnabled = settings?.ai?.enabled ?? false;
  const customTools = settings?.external_tools?.custom_tools ?? [];

  const handleToggle3d = (next: boolean) => {
    void setMod3dBaseAssetsConfig
      .mutateAsync({ dir: baseAssetsDir, autoDownload: next })
      .catch((error) => toast.error(formatAppError(error)));
  };

  const handleToggleAi = (next: boolean) => {
    void updateAiConfig
      .mutateAsync({ enabled: next })
      .catch((error) => toast.error(formatAppError(error)));
  };

  const modalTitle =
    detailModal === 'face3d'
      ? '3D Face & Part Autofill'
      : detailModal === 'catalog'
        ? 'Catalog Assets'
        : detailModal === 'ai'
          ? 'AI Integration'
          : detailModal === 'mcp'
            ? 'AI Assistant Bridge'
            : 'Custom External Tools';

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-base font-semibold text-base-content">
            {t('settings:groups.extensions', 'Extensions')}
          </h2>
          <p className="text-xs text-base-content/60">
            {t(
              'settings:extensions.desc',
              'Enable, disable, and configure optional integrations and custom tools.',
            )}
          </p>
        </div>
        <button
          type="button"
          className="btn btn-primary btn-sm gap-1.5"
          onClick={() => setDetailModal('tools')}
        >
          <Plus size={14} aria-hidden="true" />
          {t('settings:integrations.custom_tools.add_custom', 'Add custom tool')}
        </button>
      </div>

      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
        <ExtensionCard
          icon={<Box size={19} aria-hidden="true" />}
          title="3D Face & Part Autofill"
          category="3D Preview"
          description="Automatically fetch missing character face/base meshes so 3D previews render complete heads."
          enabled={autoDownload3d}
          toggleDisabled={setMod3dBaseAssetsConfig.isPending || !settings}
          onToggle={handleToggle3d}
          onOpenSettings={() => setDetailModal('face3d')}
        />

        <ExtensionCard
          icon={<Database size={19} aria-hidden="true" />}
          title="Catalog Assets"
          category="Catalog"
          description="Manage object identity packs and character aliases used for auto-matching mods."
          statusLabel="Manage"
          onOpenSettings={() => setDetailModal('catalog')}
        />

        <ExtensionCard
          icon={<Sparkles size={19} aria-hidden="true" />}
          title="AI Integration"
          category="AI"
          description="Optional endpoint for translating mod descriptions and smart assistant actions."
          enabled={aiEnabled}
          toggleDisabled={updateAiConfig.isPending || !settings}
          onToggle={handleToggleAi}
          onOpenSettings={() => setDetailModal('ai')}
        />

        <ExtensionCard
          icon={<Server size={19} aria-hidden="true" />}
          title={t('settings:extensions.mcp.title', 'AI Assistant Bridge (MCP)')}
          category={t('settings:extensions.mcp.card_category', 'Local MCP')}
          description={t(
            'settings:extensions.mcp.card_desc',
            'Let local AI assistants inspect mods, diagnose conflicts, and run guarded actions on your device.',
          )}
          enabled={mcpStatusQuery.data?.enabled ?? false}
          toggleDisabled={
            mcpStatusQuery.isLoading ||
            mcpStatusQuery.isError ||
            !mcpStatusQuery.data ||
            updateMcpMutation.isPending
          }
          onToggle={handleToggleMcp}
          statusLabel={
            mcpStatusQuery.data?.bridge_running
              ? t('settings:extensions.mcp.status_connected', 'Bridge Active')
              : mcpStatusQuery.data?.enabled
                ? t('settings:extensions.mcp.status_on', 'Enabled')
                : undefined
          }
          onOpenSettings={() => setDetailModal('mcp')}
        />

        {customTools.map((tool) => (
          <ExtensionCard
            key={tool.id}
            icon={<Terminal size={18} aria-hidden="true" />}
            title={tool.name}
            category="Custom Tool"
            description={tool.executable}
            statusLabel={tool.scope}
            onOpenSettings={() => setDetailModal('tools')}
          />
        ))}
      </div>

      <DiscoveredInModToolsSection />

      {detailModal && (
        <dialog
          open
          className="modal modal-bottom sm:modal-middle bg-overlay-mask"
          aria-modal="true"
          onClose={() => setDetailModal(null)}
        >
          <section className="modal-box flex max-h-[85vh] w-[calc(100%-1.5rem)] max-w-3xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
            <header className="flex shrink-0 items-center justify-between border-b border-base-300 px-5 py-3.5">
              <h3 className="text-base font-semibold">{modalTitle}</h3>
              <button
                type="button"
                className="btn btn-ghost btn-sm btn-square"
                aria-label={t('common:actions.close', 'Close')}
                onClick={() => setDetailModal(null)}
              >
                <X size={18} />
              </button>
            </header>
            <div className="min-h-0 flex-1 overflow-y-auto p-5">
              {detailModal === 'face3d' && <IntegrationsTab />}
              {detailModal === 'catalog' && <CatalogTab />}
              {detailModal === 'ai' && <AITab />}
              {detailModal === 'mcp' && (
                <McpServerSection
                  status={mcpStatusQuery.data}
                  isLoading={mcpStatusQuery.isLoading}
                  isSaving={updateMcpMutation.isPending}
                  onUpdateConfig={handleMcpConfigUpdate}
                  onRefreshStatus={async () => {
                    await mcpStatusQuery.refetch();
                  }}
                />
              )}
              {detailModal === 'tools' && <CustomExternalToolsSection defaultFormOpen hideHeader />}
            </div>
          </section>
          <form method="dialog" className="modal-backdrop">
            <button type="submit" onClick={() => setDetailModal(null)}>
              {t('common:actions.close', 'Close')}
            </button>
          </form>
        </dialog>
      )}
    </div>
  );
}
