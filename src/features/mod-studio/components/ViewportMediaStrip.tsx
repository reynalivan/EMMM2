import { memo } from 'react';
import { Box, Eye, EyeOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { GlossyPreviewPlan } from '@/shared/api/tauri/bindings.gen';

interface ViewportMediaStripProps {
  plan: GlossyPreviewPlan | null;
  busy: boolean;
  isRestoreNormal: boolean;
  show3dPreview: boolean;
  activeViewport: '3d' | string;
  selectedPaths: Set<string>;
  onSelectViewport: (target: '3d' | string) => void;
  onTogglePath: (relPath: string) => void;
}

function shortBasename(relPath: string): string {
  const base = relPath.split(/[\\/]/).pop() ?? relPath;
  return base.replace(/\.dds$/i, '');
}

export const ViewportMediaStrip = memo(function ViewportMediaStrip({
  plan,
  busy,
  isRestoreNormal,
  show3dPreview,
  activeViewport,
  selectedPaths,
  onSelectViewport,
  onTogglePath,
}: ViewportMediaStripProps) {
  const { t } = useTranslation('common');
  const entries = plan?.entries ?? [];

  if (!show3dPreview && entries.length === 0) return null;

  return (
    <div className="flex shrink-0 items-center gap-2 overflow-x-auto border-t border-base-content/10 bg-base-100 px-3 py-2.5">
      {show3dPreview && (
        <button
          type="button"
          aria-pressed={activeViewport === '3d'}
          className={`flex h-16 w-20 shrink-0 flex-col items-center justify-center gap-1 rounded-xl border text-[11px] font-semibold transition-all ${
            activeViewport === '3d'
              ? 'border-primary bg-primary/12 text-primary ring-1 ring-primary/40 shadow-sm'
              : 'border-base-content/15 bg-base-200/40 opacity-80 hover:border-primary/45 hover:opacity-100'
          }`}
          onClick={() => onSelectViewport('3d')}
        >
          <Box size={18} aria-hidden="true" />
          <span>{t('glossy_skin.media_card_3d')}</span>
        </button>
      )}

      {entries.map((entry) => {
        const isActive = activeViewport === entry.rel_path;
        const checked = selectedPaths.has(entry.rel_path);
        const shortName = shortBasename(entry.rel_path);
        return (
          <div
            key={entry.rel_path}
            className={`group relative flex h-16 w-40 shrink-0 items-center gap-2 rounded-xl border p-1.5 transition-all ${
              isActive
                ? 'border-primary bg-primary/10 ring-1 ring-primary/40 shadow-sm'
                : checked
                  ? 'border-base-content/15 bg-base-200/35 hover:border-primary/45'
                  : 'border-base-content/10 bg-base-200/15 opacity-55 hover:opacity-85'
            }`}
          >
            <button
              type="button"
              className="flex min-w-0 flex-1 items-center gap-2 text-left"
              title={entry.rel_path}
              onClick={() => onSelectViewport(entry.rel_path)}
            >
              {entry.mask_preview_data_url ? (
                <img
                  src={entry.mask_preview_data_url}
                  alt={entry.rel_path}
                  className="h-12 w-12 shrink-0 rounded-lg border border-base-content/15 bg-base-300/40 object-cover"
                />
              ) : (
                <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-lg border border-base-content/10 bg-base-300/40 text-[10px] font-mono opacity-60">
                  {t('glossy_skin.media_card_dds_fallback')}
                </div>
              )}
              <div className="min-w-0 flex-1">
                <div className="truncate text-[11px] font-medium">{shortName}</div>
                <div className="flex items-center gap-1 text-[10px] opacity-65">
                  <span className="font-mono">{entry.skin_coverage_pct.toFixed(0)}%</span>
                  {entry.has_backup && (
                    <span className="h-1.5 w-1.5 rounded-full bg-success" aria-hidden="true" />
                  )}
                </div>
              </div>
            </button>
            <button
              type="button"
              disabled={busy || isRestoreNormal}
              aria-label={entry.rel_path}
              aria-pressed={checked}
              title={
                checked ? t('glossy_skin.media_exclude_hint') : t('glossy_skin.media_include_hint')
              }
              className={`btn btn-circle btn-ghost btn-xs h-6 min-h-6 w-6 shrink-0 ${
                checked ? 'text-success' : 'opacity-45'
              }`}
              onClick={(e) => {
                e.stopPropagation();
                onTogglePath(entry.rel_path);
              }}
            >
              {checked ? (
                <Eye size={12} aria-hidden="true" />
              ) : (
                <EyeOff size={12} aria-hidden="true" />
              )}
            </button>
          </div>
        );
      })}
    </div>
  );
});
