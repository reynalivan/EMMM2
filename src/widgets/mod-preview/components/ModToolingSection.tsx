import { ChevronDown, ChevronUp, Wrench } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ShaderFixesPreviewList } from '@/features/shaderfixes';
import { commands } from '@/shared/api/tauri/bindings';
import { ModComponentsPanel } from './tooling/ModComponentsPanel';
import { ToolingPanels } from './tooling/ToolingPanels';
import { useModToolingState } from './tooling/useModToolingState';

interface ModToolingSectionProps {
  gameId: string;
  folderPath: string;
}

export default function ModToolingSection({ gameId, folderPath }: ModToolingSectionProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [open, setOpen] = useState(false);
  const tooling = useModToolingState(gameId, folderPath);

  return (
    <section className="space-y-2 border-t border-base-content/8 pt-3">
      {tooling.packParts.length >= 2 && (
        <div className="rounded-lg border border-base-content/10 bg-base-200/40 p-2.5 text-xs">
          <div className="mb-1.5 font-semibold">
            {t('common:pack_parts.title', { count: tooling.packParts.length })}
          </div>
          <ul className="space-y-1">
            {tooling.packParts.map((part) => (
              <li key={part.path} className="flex items-center justify-between gap-2">
                <span className="truncate">{part.name}</span>
                <input
                  type="checkbox"
                  className="toggle toggle-xs toggle-primary"
                  checked={part.is_enabled}
                  disabled={tooling.busy}
                  aria-label={part.name}
                  onChange={() => void tooling.handleTogglePackPart(part)}
                />
              </li>
            ))}
          </ul>
        </div>
      )}

      {tooling.shaderFixes.length > 0 && (
        <ShaderFixesPreviewList
          items={tooling.shaderFixes}
          busy={tooling.busy}
          onInstall={(allowOverwrite) => void tooling.handleInstallShaderFixes(allowOverwrite)}
          onUninstall={
            typeof commands.uninstallModShaderfixesCmd === 'function'
              ? () => void tooling.handleUninstallShaderFixes()
              : undefined
          }
        />
      )}

      <div className="overflow-hidden rounded-lg border border-base-content/10 bg-base-200/25">
        <button
          type="button"
          className="flex w-full items-center justify-between gap-2 px-3 py-2 text-left text-xs font-semibold text-base-content/80 transition-colors hover:bg-base-200/55"
          aria-expanded={open}
          onClick={() => setOpen((current) => !current)}
        >
          <span className="flex items-center gap-2">
            <Wrench size={13} className="text-base-content/60" aria-hidden="true" />
            <span>{t('preview:mod_tooling.title')}</span>
          </span>
          {open ? (
            <ChevronUp size={14} className="text-base-content/50" aria-hidden="true" />
          ) : (
            <ChevronDown size={14} className="text-base-content/50" aria-hidden="true" />
          )}
        </button>

        {open && (
          <div className="border-t border-base-content/10 p-3">
            <ToolingPanels
              busy={tooling.busy}
              hasBackups={tooling.hasBackups}
              outlineValue={tooling.outlineValue}
              setOutlineValue={tooling.setOutlineValue}
              transparencyValue={tooling.transparencyValue}
              setTransparencyValue={tooling.setTransparencyValue}
              patchPreview={tooling.patchPreview}
              onPatchPreview={(kind) => void tooling.handlePatchPreview(kind)}
              onPatchApply={() => void tooling.handlePatchApply()}
              onPatchRestore={() => void tooling.handlePatchRestore()}
            />
            <ModComponentsPanel gameId={gameId} folderPath={folderPath} />
          </div>
        )}
      </div>
    </section>
  );
}
