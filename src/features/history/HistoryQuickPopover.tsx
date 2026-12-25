import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import {
  ArrowRight,
  FolderOpen,
  History,
  LoaderCircle,
  Redo2,
  ShieldAlert,
  Undo2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { useSettings } from '@/entities/settings';
import { commands, type ActionHistoryEntry } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { LiquidSurface } from '@/shared/ui/liquid';
import { toast } from '@/shared/ui/toast';
import { formatRelativeTime } from './historyDisplay';
import { HistoryCategoryIcon } from './HistoryCategoryIcon';
import { executeSafeRedo, executeSafeUndo, openRecycleBinSafe } from './quickUndo';

const POPOVER_WIDTH_PX = 320;
const POPOVER_GAP_PX = 8;
const POPOVER_LIMIT = 8;

export interface HistoryQuickPopoverProps {
  open: boolean;
  gameId: string | null;
  anchorRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onOpenFullHistory: () => void;
}

export function HistoryQuickPopover({
  open,
  gameId,
  anchorRef,
  onClose,
  onOpenFullHistory,
}: HistoryQuickPopoverProps) {
  const { t, i18n } = useTranslation('history');
  const queryClient = useQueryClient();
  const { settings } = useSettings();
  const isSafeModeActive = Boolean(gameId && settings?.safety?.runtime_safe_mode_by_game?.[gameId]);

  const overlayRef = useRef<HTMLDivElement>(null);
  const loadSeqRef = useRef(0);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const [entries, setEntries] = useState<ActionHistoryEntry[]>([]);
  const [latestRedoId, setLatestRedoId] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [undoingId, setUndoingId] = useState<string | null>(null);
  const [redoing, setRedoing] = useState(false);

  const loadRecent = useCallback(async () => {
    if (!gameId) {
      setEntries([]);
      setLatestRedoId(null);
      return;
    }
    const reqId = ++loadSeqRef.current;
    setLoading(true);
    try {
      const [page, redoPage] = await Promise.all([
        commands.listActionHistory({
          game_id: gameId,
          category: null,
          search: null,
          only_undoable: true,
          limit: POPOVER_LIMIT,
          offset: 0,
        }),
        commands.listActionHistory({
          game_id: gameId,
          category: null,
          search: null,
          only_undoable: false,
          only_redoable: true,
          limit: 1,
          offset: 0,
        }),
      ]);
      if (reqId !== loadSeqRef.current) return;
      setEntries(page.items);
      setLatestRedoId(redoPage.items[0]?.id ?? null);
    } catch (err) {
      if (reqId === loadSeqRef.current) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (reqId === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [gameId]);

  useEffect(() => {
    if (!open) return;
    void loadRecent();
  }, [open, loadRecent]);

  useLayoutEffect(() => {
    if (!open) {
      setPosition(null);
      return;
    }
    const updatePosition = () => {
      const btn = anchorRef.current;
      if (!btn) return;
      const rect = btn.getBoundingClientRect();
      const width = Math.min(POPOVER_WIDTH_PX, window.innerWidth - POPOVER_GAP_PX * 2);
      const preferredLeft = rect.right - width;
      const maxLeft = Math.max(POPOVER_GAP_PX, window.innerWidth - width - POPOVER_GAP_PX);
      setPosition({
        left: Math.min(Math.max(preferredLeft, POPOVER_GAP_PX), maxLeft),
        top: rect.bottom + POPOVER_GAP_PX,
      });
    };
    updatePosition();
    window.addEventListener('resize', updatePosition);
    return () => window.removeEventListener('resize', updatePosition);
  }, [open, anchorRef]);

  useEffect(() => {
    if (!open) return;
    const handleMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (overlayRef.current?.contains(target) || anchorRef.current?.contains(target)) {
        return;
      }
      onClose();
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    document.addEventListener('mousedown', handleMouseDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [open, anchorRef, onClose]);

  const handleOpenRecycleBin = openRecycleBinSafe;

  const handleQuickRedo = async () => {
    if (!latestRedoId) return;
    setRedoing(true);
    try {
      const outcome = await executeSafeRedo(queryClient, latestRedoId);
      if (outcome.status === 'needs_review') {
        toast.warning(t('activity.redo_needs_review'));
        onClose();
        onOpenFullHistory();
        return;
      }
      if (outcome.status === 'redone') {
        await loadRecent();
      }
    } finally {
      setRedoing(false);
    }
  };

  const handleQuickUndo = async (entry: ActionHistoryEntry) => {
    if (entry.item_count !== 1) {
      toast.info(t('activity.undo_needs_review'));
      onClose();
      onOpenFullHistory();
      return;
    }
    setUndoingId(entry.id);
    try {
      const outcome = await executeSafeUndo(queryClient, entry.id);
      if (outcome.status === 'needs_review') {
        toast.info(t('activity.undo_needs_review'));
        onClose();
        onOpenFullHistory();
        return;
      }
      if (outcome.status === 'undone') {
        await loadRecent();
      }
    } finally {
      setUndoingId(null);
    }
  };

  if (!open || !position || typeof document === 'undefined') {
    return null;
  }

  return createPortal(
    <div
      ref={overlayRef}
      role="dialog"
      aria-label={t('popover.title')}
      className="fixed z-[var(--workspace-layer-popover)] w-80 max-w-[calc(100vw-16px)]"
      style={{ left: position.left, top: position.top }}
    >
      <LiquidSurface
        liquidRole="overlay"
        data-testid="history-quick-popover"
        className="w-full rounded-xl shadow-lg"
        contentClassName="flex max-h-[min(420px,calc(100dvh-96px))] flex-col p-2"
      >
        <div className="flex items-center justify-between gap-2 border-b border-base-content/10 px-2 py-1.5">
          <span className="flex items-center gap-1.5 text-xs font-semibold text-base-content">
            <History size={14} className="text-primary" aria-hidden="true" />
            {t('popover.title')}
          </span>
          <div className="flex items-center gap-1">
            {latestRedoId && (
              <button
                type="button"
                className="btn btn-ghost btn-xs gap-1 text-primary"
                disabled={redoing}
                onClick={() => void handleQuickRedo()}
              >
                {redoing ? (
                  <LoaderCircle size={12} className="animate-spin" />
                ) : (
                  <Redo2 size={12} />
                )}
                {t('actions.redo')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1 text-base-content/70"
              onClick={handleOpenRecycleBin}
            >
              <FolderOpen size={12} />
              {t('actions.open_recycle_bin')}
            </button>
          </div>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto py-1">
          {loading ? (
            <div className="flex items-center justify-center gap-2 p-6 text-xs text-base-content/60">
              <LoaderCircle size={14} className="animate-spin" />
              <span>{t('activity.details_loading')}</span>
            </div>
          ) : entries.length === 0 ? (
            <p className="p-6 text-center text-xs text-base-content/60">{t('popover.empty')}</p>
          ) : (
            <ul className="space-y-0.5">
              {entries.map((entry) => {
                const masked = isSafeModeActive && entry.contains_unsafe;
                const isUndoing = undoingId === entry.id;
                return (
                  <li
                    key={entry.id}
                    className="flex items-center justify-between gap-2 rounded-lg px-2 py-2 hover:bg-base-content/6"
                  >
                    <HistoryCategoryIcon
                      category={entry.category}
                      status={entry.status}
                      size={13}
                      boxClassName="h-7 w-7 rounded-md"
                    />
                    <div className="min-w-0 flex-1">
                      <p className="flex items-center gap-1.5 truncate text-xs font-medium text-base-content">
                        <span className="truncate">
                          {masked ? t('preview.safe_mode_masked') : entry.summary_text}
                        </span>
                        {masked && <ShieldAlert size={12} className="shrink-0 text-warning" />}
                      </p>
                      <p className="text-[11px] text-base-content/55" title={entry.created_at}>
                        {formatRelativeTime(entry.created_at, i18n?.language)}
                        {entry.item_count > 1 &&
                          ` · ${t('activity.items_count', { count: entry.item_count })}`}
                      </p>
                    </div>
                    {!masked && entry.can_undo && entry.status === 'undoable' && (
                      <button
                        type="button"
                        className="btn btn-outline btn-xs shrink-0 gap-1"
                        disabled={isUndoing}
                        onClick={() => void handleQuickUndo(entry)}
                      >
                        {isUndoing ? (
                          <LoaderCircle size={11} className="animate-spin" />
                        ) : (
                          <Undo2 size={11} />
                        )}
                        {t('actions.undo')}
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div className="border-t border-base-content/10 pt-1.5">
          <button
            type="button"
            data-testid="history-popover-see-all"
            className="btn btn-ghost btn-xs w-full justify-between text-xs font-medium text-primary"
            onClick={() => {
              onClose();
              onOpenFullHistory();
            }}
          >
            <span>{t('popover.see_all')}</span>
            <ArrowRight size={13} />
          </button>
        </div>
      </LiquidSurface>
    </div>,
    document.body,
  );
}
