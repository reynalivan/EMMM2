import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { save } from '@tauri-apps/plugin-dialog';
import { Check, Copy, ExternalLink, FileArchive, RefreshCw, Terminal, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { isEditableTarget } from '@/shared/lib/isEditableTarget';
import {
  detectLogLevel,
  logLevelToneClass,
  OPEN_LOG_DRAWER_EVENT,
  type LogLevelFilter,
} from '@/shared/lib/logLevel';
import { useToastStore } from '@/shared/ui/toast';

const MIN_HEIGHT_PX = 140;
const DEFAULT_HEIGHT_PX = 260;
const MAX_HEIGHT_VH = 0.75;
const STICK_THRESHOLD_PX = 24;

export function LogDrawer() {
  const { t } = useTranslation(['layout', 'common']);
  const addToast = useToastStore((state) => state.addToast);
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState<LogLevelFilter>('ALL');
  const [height, setHeight] = useState(DEFAULT_HEIGHT_PX);
  const [copied, setCopied] = useState(false);
  const [exportingBundle, setExportingBundle] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const stickRef = useRef(true);
  const dragStartRef = useRef<{ y: number; height: number } | null>(null);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.code === 'Backquote') {
        if (isEditableTarget(event.target)) return;
        event.preventDefault();
        setOpen((prev) => !prev);
      }
    };
    const onOpenDrawer = () => setOpen(true);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener(OPEN_LOG_DRAWER_EVENT, onOpenDrawer);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener(OPEN_LOG_DRAWER_EVENT, onOpenDrawer);
    };
  }, []);

  const {
    data: lines = [],
    isFetching,
    error,
    refetch,
  } = useQuery<string[]>({
    queryKey: ['app-logs-drawer'],
    queryFn: () => commands.getLogs(300, null),
    enabled: open,
    refetchInterval: open ? 4000 : false,
    staleTime: 0,
  });

  const errorCount = useMemo(
    () => lines.filter((line) => detectLogLevel(line) === 'ERROR').length,
    [lines],
  );
  const warnCount = useMemo(
    () => lines.filter((line) => detectLogLevel(line) === 'WARN').length,
    [lines],
  );
  const infoCount = useMemo(
    () => lines.filter((line) => detectLogLevel(line) === 'INFO').length,
    [lines],
  );

  const visibleLines = useMemo(() => {
    if (filter === 'ALL') return lines;
    return lines.filter((line) => detectLogLevel(line) === filter);
  }, [filter, lines]);

  useEffect(() => {
    if (!open || !stickRef.current || !scrollRef.current) return;
    scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
  }, [open, visibleLines]);

  const handleScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    stickRef.current = el.scrollHeight - el.scrollTop - el.clientHeight <= STICK_THRESHOLD_PX;
  }, []);

  const handleResizePointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    dragStartRef.current = { y: event.clientY, height };
  };

  const handleResizePointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!dragStartRef.current) return;
    const maxPx = Math.floor(window.innerHeight * MAX_HEIGHT_VH);
    const delta = dragStartRef.current.y - event.clientY;
    setHeight(Math.max(MIN_HEIGHT_PX, Math.min(maxPx, dragStartRef.current.height + delta)));
  };

  const handleResizePointerUp = () => {
    dragStartRef.current = null;
  };

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(visibleLines.join('\n'));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  };

  const handleExportSupportBundle = async () => {
    setExportingBundle(true);
    try {
      const destPath = await save({
        defaultPath: 'emmm-support-bundle.zip',
        filters: [{ name: 'ZIP Archive', extensions: ['zip'] }],
      });
      if (!destPath) return;
      const saved = await commands.exportDiagnosticBundleCmd(destPath);
      addToast('success', `Support bundle saved to ${saved}`);
    } catch (err) {
      addToast('error', formatAppError(err));
    } finally {
      setExportingBundle(false);
    }
  };

  if (!open) return null;

  return (
    <section
      aria-label={t('layout:log_drawer.title')}
      data-browser-overlay="true"
      style={{ height }}
      className="fixed inset-x-0 bottom-0 z-[var(--workspace-layer-overlay)] flex flex-col border-t border-base-content/15 bg-base-100/95 backdrop-blur-md"
    >
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label={t('layout:log_drawer.resize')}
        onPointerDown={handleResizePointerDown}
        onPointerMove={handleResizePointerMove}
        onPointerUp={handleResizePointerUp}
        onPointerCancel={handleResizePointerUp}
        className="h-1.5 w-full cursor-ns-resize bg-transparent transition-colors hover:bg-primary/30"
      />
      <div className="flex items-center justify-between gap-2 border-b border-base-content/10 px-3 py-1.5">
        <div className="flex items-center gap-2">
          <Terminal size={14} className="text-primary" aria-hidden="true" />
          <span className="text-xs font-semibold">{t('layout:log_drawer.title')}</span>
          <div role="tablist" className="join">
            {(['ALL', 'INFO', 'WARN', 'ERROR'] as const).map((tab) => {
              const count =
                tab === 'ERROR'
                  ? errorCount
                  : tab === 'WARN'
                    ? warnCount
                    : tab === 'INFO'
                      ? infoCount
                      : lines.length;
              return (
                <button
                  key={tab}
                  role="tab"
                  type="button"
                  aria-selected={filter === tab}
                  onClick={() => setFilter(tab)}
                  className={`join-item btn btn-xs ${filter === tab ? 'btn-primary' : 'btn-ghost'}`}
                >
                  {t(`layout:log_drawer.filter.${tab.toLowerCase()}`)}
                  {count > 0 && <span className="ml-1 font-mono text-[10px]">{count}</span>}
                </button>
              );
            })}
          </div>
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            onClick={() => void handleCopy()}
            title={t('layout:log_drawer.copy')}
            aria-label={t('layout:log_drawer.copy')}
          >
            {copied ? <Check size={13} className="text-success" /> : <Copy size={13} />}
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1"
            disabled={exportingBundle}
            onClick={() => void handleExportSupportBundle()}
            title={t('common:startup_recovery.export_bundle', 'Export Support Bundle')}
            aria-label={t('common:startup_recovery.export_bundle', 'Export Support Bundle')}
          >
            <FileArchive size={13} aria-hidden="true" />
            <span className="hidden sm:inline">
              {t('layout:log_drawer.support_bundle', 'Support Bundle')}
            </span>
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            onClick={() => void refetch()}
            disabled={isFetching}
            title={t('layout:log_drawer.refresh')}
            aria-label={t('layout:log_drawer.refresh')}
          >
            <RefreshCw size={13} className={isFetching ? 'animate-spin' : ''} />
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            onClick={() =>
              void commands.openLogFolder().catch((err: unknown) => {
                addToast('error', formatAppError(err));
              })
            }
            title={t('layout:log_drawer.open_folder')}
            aria-label={t('layout:log_drawer.open_folder')}
          >
            <ExternalLink size={13} />
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            onClick={() => setOpen(false)}
            aria-label={t('common:actions.close')}
          >
            <X size={14} />
          </button>
        </div>
      </div>
      <div
        ref={scrollRef}
        onScroll={handleScroll}
        className="min-h-0 flex-1 overflow-auto px-3 py-2 font-mono text-[11px] leading-5"
      >
        {error ? (
          <p className="text-error" role="alert">
            {formatAppError(error)}
          </p>
        ) : visibleLines.length === 0 ? (
          <p className="text-base-content/60">{t('layout:log_drawer.empty')}</p>
        ) : (
          visibleLines.map((line, index) => (
            <div
              key={`${index}-${line.slice(0, 16)}`}
              className={`whitespace-pre-wrap break-all ${logLevelToneClass(line)}`}
            >
              {line}
            </div>
          ))
        )}
      </div>
    </section>
  );
}
