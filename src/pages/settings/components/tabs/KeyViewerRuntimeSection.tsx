import { useQueryClient } from '@tanstack/react-query';
import { AlertTriangle } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  KeyViewerOverlayTheme,
  KeyViewerRuntimeDiagnostics,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { formatKeybindDisplay } from '@/shared/lib/keybindLabels';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsRow, SettingsSection } from '../SettingsLayout';
import KeyViewerPreviewPanel from './KeyViewerPreviewPanel';

function formatRuntimeSyncTime(value: number | null | undefined): string | null {
  if (value === null || value === undefined) return null;
  return new Intl.DateTimeFormat(undefined, {
    dateStyle: 'medium',
    timeStyle: 'medium',
  }).format(new Date(value));
}

interface KeyViewerRuntimeSectionProps {
  gameId: string;
  runtime: KeyViewerRuntimeDiagnostics | undefined;
  isLoading: boolean;
  isError: boolean;
  overlayTheme?: KeyViewerOverlayTheme;
  bgOpacityPct?: number;
  hasUnsavedChanges?: boolean;
}

export function KeyViewerRuntimeSection({
  gameId,
  runtime,
  isLoading,
  isError,
  overlayTheme = 'dark_glass',
  bgOpacityPct = 92,
  hasUnsavedChanges = false,
}: KeyViewerRuntimeSectionProps) {
  const { t } = useTranslation(['settings']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const [disablingDebugger, setDisablingDebugger] = useState(false);

  const hasDebuggerActive = Boolean(
    runtime?.diagnostics?.some((item) => item.startsWith('DebuggerActive:')),
  );

  const handleDisableDebugger = async () => {
    setDisablingDebugger(true);
    try {
      const result = await commands.setRuntimeIncludeEnabled(gameId, 'debugger_ini', false);
      addToast('success', result.message);
      await publishQueryInvalidations(
        queryClient,
        [
          ['keyviewerRuntimeDiagnostics', gameId],
          ['keyviewerPreview', gameId],
          ['runtimeLibraryStatus', gameId],
        ],
        'active',
      );
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setDisablingDebugger(false);
    }
  };

  const publication = runtime?.publication
    ? t(`settings:hotkeys.runtime.publication.${runtime.publication}`)
    : isError
      ? t('settings:hotkeys.runtime.unavailable')
      : isLoading
        ? t('settings:hotkeys.runtime.loading')
        : t('settings:hotkeys.runtime.not_synced');

  const reload = runtime?.reload
    ? t(`settings:hotkeys.runtime.reload.${runtime.reload}`, {
        binding: runtime.reload_binding ?? t('settings:hotkeys.runtime.binding_unavailable'),
      })
    : isError
      ? t('settings:hotkeys.runtime.unavailable')
      : isLoading
        ? t('settings:hotkeys.runtime.loading')
        : t('settings:hotkeys.runtime.not_attempted');

  return (
    <SettingsSection
      id="keyviewer-runtime-heading"
      title={t('settings:hotkeys.runtime.title')}
      description={t('settings:hotkeys.runtime.desc')}
    >
      <div aria-live="polite">
        <SettingsRow
          label={t('settings:hotkeys.runtime.last_sync')}
          control={
            <span className="text-sm text-base-content/70">
              {isLoading
                ? t('settings:hotkeys.runtime.loading')
                : (formatRuntimeSyncTime(runtime?.last_sync_unix_ms) ??
                  t('settings:hotkeys.runtime.not_synced'))}
            </span>
          }
        />
        <SettingsRow
          label={t('settings:hotkeys.runtime.snapshot')}
          control={<span className="text-sm text-base-content/70">{publication}</span>}
        />
        <SettingsRow
          label={t('settings:hotkeys.runtime.reload_status')}
          control={<span className="text-sm text-base-content/70">{reload}</span>}
        />
        <SettingsRow
          label={t('settings:hotkeys.runtime.reload_binding')}
          control={
            <span className="font-mono text-sm text-base-content/70">
              {isLoading
                ? t('settings:hotkeys.runtime.loading')
                : runtime?.reload_binding
                  ? (() => {
                      const info = formatKeybindDisplay(runtime.reload_binding);
                      return info.hasFriendlyHint ? `${info.display} (${info.raw})` : info.display;
                    })()
                  : t('settings:hotkeys.runtime.binding_unavailable')}
            </span>
          }
        />
        <SettingsRow
          label={t('settings:hotkeys.runtime.generation_cleanup')}
          description={
            runtime?.cleanup_automatic_disabled
              ? t('settings:hotkeys.runtime.cleanup_disabled_desc')
              : undefined
          }
          control={
            <span className="text-sm text-base-content/70">
              {isLoading
                ? t('settings:hotkeys.runtime.loading')
                : runtime?.cleanup_automatic_disabled
                  ? t('settings:hotkeys.runtime.cleanup_disabled')
                  : isError
                    ? t('settings:hotkeys.runtime.unavailable')
                    : t('settings:hotkeys.runtime.cleanup_enabled')}
            </span>
          }
        />
      </div>
      {runtime?.diagnostics && runtime.diagnostics.length > 0 && (
        <div
          role="alert"
          className="alert alert-warning mt-3 flex-wrap justify-between py-2 text-xs"
        >
          <div className="flex min-w-0 flex-1 items-start gap-2">
            <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
            <ul className="list-disc space-y-0.5 pl-4">
              {runtime.diagnostics.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
          </div>
          {hasDebuggerActive && (
            <button
              type="button"
              className="btn btn-warning btn-xs shrink-0"
              disabled={disablingDebugger}
              onClick={() => void handleDisableDebugger()}
            >
              {t('settings:maintenance.runtime_libraries.disable_debugger')}
            </button>
          )}
        </div>
      )}
      <KeyViewerPreviewPanel
        gameId={gameId}
        overlayTheme={overlayTheme}
        bgOpacityPct={bgOpacityPct}
        hasUnsavedChanges={hasUnsavedChanges}
      />
    </SettingsSection>
  );
}
