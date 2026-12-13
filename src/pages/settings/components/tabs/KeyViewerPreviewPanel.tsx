import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Eye, RefreshCw, AlertTriangle } from 'lucide-react';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';

interface KeyViewerPreviewPanelProps {
  gameId: string;
}

export default function KeyViewerPreviewPanel({ gameId }: KeyViewerPreviewPanelProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [expanded, setExpanded] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);

  const previewQuery = useQuery({
    queryKey: ['keyviewerPreview', gameId],
    queryFn: () => commands.getKeyviewerPreview(gameId),
    enabled: expanded,
  });

  const data = previewQuery.data;
  const panels = data?.panels ?? [];
  const activeIndex = selectedIndex < panels.length ? selectedIndex : 0;
  const activePanel = panels[activeIndex] ?? null;

  return (
    <div className="mt-4 border-t border-base-content/10 pt-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button
          type="button"
          className="btn btn-sm btn-outline gap-2"
          aria-expanded={expanded}
          onClick={() => setExpanded((current) => !current)}
        >
          <Eye size={14} aria-hidden="true" />
          {expanded ? t('settings:hotkeys.preview.hide') : t('settings:hotkeys.preview.show')}
        </button>

        {expanded && (
          <button
            type="button"
            className="btn btn-sm btn-ghost gap-1.5"
            disabled={previewQuery.isFetching}
            onClick={() => void previewQuery.refetch()}
          >
            <RefreshCw
              size={14}
              aria-hidden="true"
              className={previewQuery.isFetching ? 'animate-spin' : undefined}
            />
            {t('settings:hotkeys.preview.refresh')}
          </button>
        )}
      </div>

      {expanded && (
        <div className="mt-3 space-y-3 rounded-lg border border-base-content/10 bg-base-200/40 p-3">
          {previewQuery.isLoading ? (
            <p className="text-sm text-base-content/70">{t('settings:hotkeys.runtime.loading')}</p>
          ) : previewQuery.isError ? (
            <div role="alert" className="alert alert-error text-sm">
              <span>{formatAppError(previewQuery.error)}</span>
            </div>
          ) : data ? (
            <>
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <span className="badge badge-sm badge-outline font-mono">
                  {t('settings:hotkeys.preview.namespace')}:{' '}
                  {data.text_namespace || t('settings:hotkeys.runtime.unavailable')}
                </span>
                <span
                  className={`badge badge-sm ${
                    data.renderer_available ? 'badge-success' : 'badge-warning'
                  }`}
                >
                  {data.renderer_available
                    ? t('settings:hotkeys.preview.renderer_ready')
                    : t('settings:hotkeys.preview.renderer_missing')}
                </span>
                <span className="badge badge-sm badge-outline font-mono">
                  {t('settings:hotkeys.preview.slots')}:{' '}
                  {data.callback_slots.length > 0 ? data.callback_slots.join(', ') : '—'}
                </span>
                <span className="badge badge-sm badge-outline font-mono">
                  {t('settings:hotkeys.runtime.reload_binding')}:{' '}
                  {data.reload_binding ?? t('settings:hotkeys.runtime.binding_unavailable')}
                </span>
              </div>

              {data.diagnostics.length > 0 && (
                <div role="alert" className="alert alert-warning text-xs py-2">
                  <AlertTriangle size={14} className="shrink-0" aria-hidden="true" />
                  <ul className="list-disc pl-4 space-y-0.5">
                    {data.diagnostics.map((item) => (
                      <li key={item}>{item}</li>
                    ))}
                  </ul>
                </div>
              )}

              {panels.length === 0 ? (
                <p className="text-sm text-base-content/65">
                  {t('settings:hotkeys.preview.empty')}
                </p>
              ) : (
                <div className="space-y-2">
                  <div
                    className="flex flex-wrap gap-1.5"
                    role="tablist"
                    aria-label={t('settings:hotkeys.preview.panels_label')}
                  >
                    {panels.map((panel, index) => (
                      <button
                        key={`${panel.object_name}-${index}`}
                        type="button"
                        role="tab"
                        aria-selected={index === activeIndex}
                        className={`btn btn-xs ${
                          index === activeIndex
                            ? 'btn-primary'
                            : 'btn-ghost border border-base-content/15'
                        }`}
                        onClick={() => setSelectedIndex(index)}
                      >
                        {panel.object_name}
                      </button>
                    ))}
                  </div>

                  {activePanel && (
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center gap-2 text-xs text-base-content/70">
                        <span>
                          {t('settings:hotkeys.preview.tier')}:{' '}
                          <strong className="font-mono text-base-content">
                            {activePanel.sentinel_tier}
                          </strong>{' '}
                          ({activePanel.sentinel_count})
                        </span>
                        <span>
                          {t('settings:hotkeys.preview.confidence')}:{' '}
                          <strong className="text-base-content">{activePanel.confidence}</strong>
                        </span>
                        {activePanel.source_mods.length > 0 && (
                          <span>
                            {t('settings:hotkeys.preview.sources')}:{' '}
                            {activePanel.source_mods.join(', ')}
                          </span>
                        )}
                      </div>
                      <pre className="max-h-56 overflow-auto rounded-md border border-base-content/10 bg-base-100 p-3 font-mono text-xs leading-relaxed text-base-content">
                        {activePanel.rendered_text}
                      </pre>
                    </div>
                  )}
                </div>
              )}

              {data.unmatched_enabled_mods.length > 0 && (
                <div className="text-xs text-base-content/70">
                  <span className="font-medium text-base-content">
                    {t('settings:hotkeys.preview.unmatched_mods')}:
                  </span>{' '}
                  {data.unmatched_enabled_mods.join(', ')}
                </div>
              )}
            </>
          ) : null}
        </div>
      )}
    </div>
  );
}
