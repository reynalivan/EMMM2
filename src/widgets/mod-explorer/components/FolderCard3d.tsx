import { useEffect, useRef, type ReactNode } from 'react';
import { Box, Maximize2, Shield } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { cn } from '../../../shared/lib/utils';

const HOVER_ATTACH_DELAY_MS = 120;

export function FolderCard3dMediaLayer({
  snapshotUrl,
  isLiveTarget,
  safeModeActive,
  liveViewportSlot,
}: {
  snapshotUrl?: string | null;
  isLiveTarget: boolean;
  safeModeActive: boolean;
  liveViewportSlot?: ReactNode;
}) {
  if (safeModeActive) return null;
  return (
    <>
      {snapshotUrl && !isLiveTarget && (
        <img
          src={snapshotUrl}
          alt=""
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 z-[2] h-full w-full object-cover object-top opacity-95"
        />
      )}
      {isLiveTarget && liveViewportSlot && (
        <div
          className="absolute inset-0 z-[3] overflow-hidden bg-base-300"
          data-testid="folder-card-3d-live-slot"
        >
          {liveViewportSlot}
        </div>
      )}
    </>
  );
}

interface FolderCard3dProps {
  folder: WorkspaceExplorerNode;
  isLiveTarget: boolean;
  safeModeActive: boolean;
  webGpuAvailable: boolean;
  onRequestLive: (folderPath: string | null) => void;
  onOpenStudio: (folder: WorkspaceExplorerNode) => void;
  children: ReactNode;
}

export function FolderCard3d({
  folder,
  isLiveTarget,
  safeModeActive,
  webGpuAvailable,
  onRequestLive,
  onOpenStudio,
  children,
}: FolderCard3dProps) {
  const { t } = useTranslation(['grid']);
  const hoverTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const isModNode = folder.node_kind === 'terminal_mod';
  const canPreview3d = !safeModeActive && isModNode;

  useEffect(() => {
    return () => {
      if (hoverTimerRef.current !== null) {
        clearTimeout(hoverTimerRef.current);
      }
    };
  }, []);

  const scheduleAttach = () => {
    if (!canPreview3d || !webGpuAvailable) return;
    if (hoverTimerRef.current !== null) {
      clearTimeout(hoverTimerRef.current);
    }
    hoverTimerRef.current = setTimeout(() => {
      hoverTimerRef.current = null;
      onRequestLive(folder.path);
    }, HOVER_ATTACH_DELAY_MS);
  };

  const cancelAttach = () => {
    if (hoverTimerRef.current !== null) {
      clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
    if (isLiveTarget) {
      onRequestLive(null);
    }
  };

  return (
    <div
      className={cn(
        'group/card3d relative h-full min-w-0 rounded-xl transition-shadow duration-150',
        isLiveTarget ? 'ring-2 ring-primary/50 shadow-lg' : '',
      )}
      onPointerEnter={scheduleAttach}
      onPointerLeave={cancelAttach}
      onFocusCapture={() => {
        if (canPreview3d && webGpuAvailable) {
          onRequestLive(folder.path);
        }
      }}
      onBlurCapture={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null) && isLiveTarget) {
          onRequestLive(null);
        }
      }}
      data-testid="folder-card-3d"
      data-live={isLiveTarget ? 'true' : 'false'}
    >
      {children}

      <div className="pointer-events-none absolute inset-x-0 top-0 z-[60] aspect-[4/5]">
        <div className="absolute bottom-2 right-2 flex items-center gap-1">
          {canPreview3d && (
            <span
              className="badge badge-xs gap-1 border border-base-content/15 bg-base-100/95 font-semibold text-base-content shadow-sm"
              title={webGpuAvailable ? t('toolbar.view_cards3d') : t('toolbar.cards3d_unavailable')}
            >
              <Box size={10} aria-hidden="true" />
              {t('toolbar.cards3d_badge')}
            </span>
          )}
          {safeModeActive && isModNode && (
            <span className="badge badge-xs gap-1 border border-warning/30 bg-base-100/95 text-warning shadow-sm">
              <Shield size={10} aria-hidden="true" />
              {t('toolbar.cards3d_safe_masked')}
            </span>
          )}
          {canPreview3d && (
            <button
              type="button"
              className="pointer-events-auto btn btn-circle btn-xs border border-base-content/15 bg-base-100/95 text-base-content opacity-75 shadow-sm transition-opacity hover:bg-base-100 hover:opacity-100 focus-visible:opacity-100 group-hover/card3d:opacity-100"
              aria-label={t('toolbar.cards3d_expand')}
              title={t('toolbar.cards3d_expand')}
              data-testid="folder-card-3d-expand"
              onClick={(event) => {
                event.stopPropagation();
                onOpenStudio(folder);
              }}
            >
              <Maximize2 size={11} aria-hidden="true" />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
