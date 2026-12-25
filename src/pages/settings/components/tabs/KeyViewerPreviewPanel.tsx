import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Eye, RefreshCw, AlertTriangle } from 'lucide-react';
import { commands } from '@/shared/api/tauri/bindings';
import type { KeyViewerOverlayTheme } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { clampPercent, KEYVIEWER_THEME_PREVIEW_STYLES } from '../../utils/keyViewerLayoutMath';

interface KeyViewerPreviewPanelProps {
  gameId: string;
  overlayTheme?: KeyViewerOverlayTheme;
  bgOpacityPct?: number;
  hasUnsavedChanges?: boolean;
}

export default function KeyViewerPreviewPanel({
  gameId,
  overlayTheme = 'dark_glass',
  bgOpacityPct = 92,
  hasUnsavedChanges = false,
}: KeyViewerPreviewPanelProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [expanded, setExpanded] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [selectedPage, setSelectedPage] = useState(0);
  const previewThemeStyle =
    KEYVIEWER_THEME_PREVIEW_STYLES[overlayTheme] ?? KEYVIEWER_THEME_PREVIEW_STYLES.dark_glass;
  const previewAlpha = clampPercent(bgOpacityPct, 35, 98) / 100;

  const previewQuery = useQuery({
    queryKey: ['keyviewerPreview', gameId],
    queryFn: () => commands.getKeyviewerPreview(gameId),
    enabled: expanded,
  });

  const data = previewQuery.data;
  const panels = data?.panels ?? [];
  const activeIndex = selectedIndex < panels.length ? selectedIndex : 0;
  const activePanel = panels[activeIndex] ?? null;
  const cardPages =
    activePanel?.card_pages && activePanel.card_pages.length > 0 ? activePanel.card_pages : [];
  const panelPages =
    activePanel?.pages && activePanel.pages.length > 0
      ? activePanel.pages
      : activePanel
        ? [activePanel.rendered_text]
        : [];
  const isCardPreview = cardPages.length > 0;
  const totalPages = isCardPreview ? cardPages.length : panelPages.length;
  const clampedPage = selectedPage < totalPages ? selectedPage : 0;
  const activeCardDataUrl = isCardPreview ? (cardPages[clampedPage] ?? '') : '';
  const activePageText = panelPages[clampedPage] ?? activePanel?.rendered_text ?? '';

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
          {expanded
            ? t('settings:hotkeys.runtime.preview.hide')
            : t('settings:hotkeys.runtime.preview.show')}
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
            {t('settings:hotkeys.runtime.preview.refresh')}
          </button>
        )}
      </div>

      {expanded && (
        <div className="mt-3 space-y-3 rounded-lg border border-base-content/10 bg-base-200/40 p-3">
          {hasUnsavedChanges && (
            <p className="text-xs text-info">
              {t('settings:hotkeys.runtime.preview.unsaved_notice')}
            </p>
          )}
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
                  {t('settings:hotkeys.runtime.preview.namespace')}:{' '}
                  {data.text_namespace || t('settings:hotkeys.runtime.unavailable')}
                </span>
                <span
                  className={`badge badge-sm ${
                    data.renderer_available ? 'badge-success' : 'badge-warning'
                  }`}
                >
                  {data.renderer_available
                    ? t('settings:hotkeys.runtime.preview.renderer_ready')
                    : t('settings:hotkeys.runtime.preview.renderer_missing')}
                </span>
                <span className="badge badge-sm badge-outline font-mono">
                  {t('settings:hotkeys.runtime.preview.slots')}:{' '}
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
                  {t('settings:hotkeys.runtime.preview.empty')}
                </p>
              ) : (
                <div className="space-y-2">
                  <div
                    className="flex flex-wrap gap-1.5"
                    role="tablist"
                    aria-label={t('settings:hotkeys.runtime.preview.panels_label')}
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
                        onClick={() => {
                          setSelectedIndex(index);
                          setSelectedPage(0);
                        }}
                      >
                        <span>{panel.object_name}</span>
                        {(panel.conflicts?.length ?? 0) > 0 && (
                          <span
                            className="badge badge-warning badge-xs px-1 font-mono"
                            title={t('settings:hotkeys.runtime.preview.conflicts_badge', {
                              count: panel.conflicts?.length ?? 0,
                            })}
                          >
                            !
                          </span>
                        )}
                      </button>
                    ))}
                  </div>

                  {activePanel && (
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center gap-2 text-xs text-base-content/70">
                        <span className="badge badge-xs badge-outline font-mono">
                          {activePanel.object_type}
                        </span>
                        <span>
                          {t('settings:hotkeys.runtime.preview.tier')}:{' '}
                          <strong className="font-mono text-base-content">
                            {activePanel.sentinel_tier}
                          </strong>{' '}
                          ({activePanel.sentinel_count})
                        </span>
                        <span>
                          {t('settings:hotkeys.runtime.preview.confidence')}:{' '}
                          <strong className="text-base-content">{activePanel.confidence}</strong>
                        </span>
                        {activePanel.source_mods.length > 0 && (
                          <span>
                            {t('settings:hotkeys.runtime.preview.sources')}:{' '}
                            {activePanel.source_mods.join(', ')}
                          </span>
                        )}
                        {(activePanel.conflicts?.length ?? 0) > 0 && (
                          <span className="badge badge-warning badge-xs gap-1">
                            <AlertTriangle size={10} aria-hidden="true" />
                            {t('settings:hotkeys.runtime.preview.conflicts_badge', {
                              count: activePanel.conflicts?.length ?? 0,
                            })}
                          </span>
                        )}
                      </div>
                      {(activePanel.conflicts?.length ?? 0) > 0 && (
                        <div
                          className="rounded-md border border-warning/35 bg-warning/10 p-2 text-xs space-y-1"
                          role="alert"
                        >
                          <div className="flex items-center gap-1.5 font-medium text-warning">
                            <AlertTriangle size={13} aria-hidden="true" />
                            <span>{t('settings:hotkeys.runtime.preview.conflicts_title')}</span>
                          </div>
                          <ul className="space-y-1 pl-4 text-base-content/80">
                            {activePanel.conflicts?.map((conflict) => (
                              <li
                                key={conflict.canonical_key}
                                className="flex flex-wrap items-center gap-1.5"
                              >
                                <kbd className="kbd kbd-xs font-mono">
                                  {conflict.display_binding}
                                </kbd>
                                {conflict.entries.map((entry) => (
                                  <span key={entry} className="badge badge-ghost badge-xs">
                                    {entry}
                                  </span>
                                ))}
                              </li>
                            ))}
                          </ul>
                        </div>
                      )}
                      {isCardPreview ? (
                        <div className="flex justify-center overflow-auto rounded-md border border-base-content/15 bg-base-300/30 p-3">
                          <img
                            data-testid="keyviewer-card-preview-image"
                            src={activeCardDataUrl}
                            alt={t('settings:hotkeys.runtime.preview.card_alt', {
                              name: activePanel.object_name,
                              page: clampedPage + 1,
                            })}
                            className="max-h-72 w-auto rounded-md object-contain"
                          />
                        </div>
                      ) : (
                        <pre
                          data-testid="keyviewer-generated-preview-box"
                          style={{
                            backgroundColor: `rgba(${previewThemeStyle.bgRgb}, ${previewAlpha.toFixed(2)})`,
                            borderColor: previewThemeStyle.borderColor,
                            color: previewThemeStyle.textColor,
                          }}
                          className="max-h-56 overflow-auto rounded-md border p-3 font-mono text-xs leading-relaxed"
                        >
                          {activePageText}
                        </pre>
                      )}
                      {totalPages > 1 && (
                        <div className="flex items-center justify-end gap-2 text-xs">
                          <button
                            type="button"
                            className="btn btn-xs btn-ghost border border-base-content/15"
                            disabled={clampedPage === 0}
                            onClick={() => setSelectedPage((page) => Math.max(0, page - 1))}
                          >
                            {t('settings:hotkeys.runtime.preview.prev_page')}
                          </button>
                          <span className="font-mono text-base-content/75">
                            {t('settings:hotkeys.runtime.preview.page_label', {
                              page: clampedPage + 1,
                              total: totalPages,
                            })}
                          </span>
                          <button
                            type="button"
                            className="btn btn-xs btn-ghost border border-base-content/15"
                            disabled={clampedPage + 1 >= totalPages}
                            onClick={() =>
                              setSelectedPage((page) => Math.min(totalPages - 1, page + 1))
                            }
                          >
                            {t('settings:hotkeys.runtime.preview.next_page')}
                          </button>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}

              {data.unmatched_enabled_mods.length > 0 && (
                <div className="text-xs text-base-content/70">
                  <span className="font-medium text-base-content">
                    {t('settings:hotkeys.runtime.preview.unmatched_mods')}:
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
