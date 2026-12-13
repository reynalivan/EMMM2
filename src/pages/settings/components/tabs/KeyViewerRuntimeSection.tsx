import { useTranslation } from 'react-i18next';
import type { KeyViewerRuntimeDiagnostics } from '@/shared/api/tauri/bindings.gen';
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
}

export function KeyViewerRuntimeSection({
  gameId,
  runtime,
  isLoading,
  isError,
}: KeyViewerRuntimeSectionProps) {
  const { t } = useTranslation(['settings']);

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
                : (runtime?.reload_binding ?? t('settings:hotkeys.runtime.binding_unavailable'))}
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
      <KeyViewerPreviewPanel gameId={gameId} />
    </SettingsSection>
  );
}
