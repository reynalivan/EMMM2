import { useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Download,
  FileArchive,
  Inbox,
  Loader2,
  Pause,
  Play,
  ShieldCheck,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserDownloadDto, DiscoverFileEntryDto } from '@/shared/api/tauri/bindings';
import { formatBytes } from '@/shared/lib/utils/formatters';
import type {
  DiscoverInstallAction,
  TrackedDiscoverInstall,
} from '../../model/useDiscoverInstallStore';
import { FileContentsTree } from './FileContentsTree';

interface DetailFileRowProps {
  file: DiscoverFileEntryDto;
  matchingDownload: BrowserDownloadDto | undefined;
  trackedInstall?: TrackedDiscoverInstall;
  installingFileId: number | null;
  highlighted: boolean;
  pausePending: boolean;
  resumePending: boolean;
  cancelPending: boolean;
  onInstall: (file: DiscoverFileEntryDto, action: DiscoverInstallAction) => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onOpenModInbox: () => void;
}

export function DetailFileRow({
  file,
  matchingDownload,
  trackedInstall,
  installingFileId,
  highlighted,
  pausePending,
  resumePending,
  cancelPending,
  onInstall,
  onPause,
  onResume,
  onCancel,
  onOpenModInbox,
}: DetailFileRowProps) {
  const { t } = useTranslation('discover');
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!menuRef.current?.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setMenuOpen(false);
    };
    document.addEventListener('mousedown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [menuOpen]);

  const isInstalling = trackedInstall?.phase === 'installing';
  const isTransferring =
    isInstalling ||
    installingFileId === file.id ||
    matchingDownload?.status === 'requested' ||
    matchingDownload?.status === 'in_progress';
  const isPaused = matchingDownload?.status === 'paused';
  const showProgressRow =
    matchingDownload &&
    (matchingDownload.status === 'requested' ||
      matchingDownload.status === 'in_progress' ||
      matchingDownload.status === 'paused');
  const pct =
    matchingDownload?.bytes_total && matchingDownload.bytes_total > 0
      ? Math.min(
          100,
          Math.round((matchingDownload.bytes_received / matchingDownload.bytes_total) * 100),
        )
      : 0;
  const avClean = !file.av_result || /clean|ok|pass|safe/i.test(file.av_result);
  const warnings = file.analysis_warnings ?? [];

  return (
    <div
      className={`space-y-2 rounded-lg border bg-base-100 p-3.5 ${
        highlighted ? 'border-primary ring-2 ring-primary/40' : 'border-base-content/10'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-base-content/10 bg-base-200 text-primary">
            <FileArchive className="h-4 w-4" />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="truncate text-xs font-semibold text-base-content">
                {file.file_name}
              </span>
              {file.version && (
                <span className="badge badge-xs badge-ghost font-mono tabular-nums">
                  v{file.version.replace(/^v/i, '')}
                </span>
              )}
              {file.is_archived && (
                <span className="badge badge-xs badge-ghost text-base-content/65">
                  {t('detail.archived_badge')}
                </span>
              )}
              {file.contains_exe && (
                <span className="badge badge-xs badge-error gap-1 font-medium">
                  <AlertTriangle className="h-2.5 w-2.5" aria-hidden="true" />
                  {t('detail.contains_exe_badge', 'Contains .exe')}
                </span>
              )}
              {warnings.map((warn, wIdx) => (
                <span key={wIdx} className="badge badge-xs badge-warning" title={warn}>
                  {warn}
                </span>
              ))}
            </div>
            {file.description && (
              <p className="mt-0.5 truncate text-[11px] text-base-content/70">{file.description}</p>
            )}
            <div className="mt-0.5 flex flex-wrap items-center gap-3 text-[11px] text-base-content/75 tabular-nums">
              <span className="font-mono">
                {file.filesize > 0 ? formatBytes(file.filesize) : '-'}
              </span>
              <span>
                {t('detail.downloads_count', {
                  count: file.download_count.toLocaleString(),
                })}
              </span>
              <span
                title={file.analysis_verbose ?? undefined}
                className={`inline-flex items-center gap-1 ${
                  avClean ? 'text-success' : 'text-warning'
                }`}
              >
                <ShieldCheck className="h-3 w-3" aria-hidden="true" />
                {file.av_result || t('detail.scanned_clean')}
              </span>
            </div>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {matchingDownload?.status === 'finished' &&
            (!trackedInstall ||
              trackedInstall.action === 'download_only' ||
              trackedInstall.phase === 'needs_review') && (
              <button
                type="button"
                onClick={onOpenModInbox}
                className="btn btn-outline btn-success btn-sm gap-1.5"
              >
                <Inbox className="h-3.5 w-3.5" />
                <span>{t('detail.open_mod_inbox')}</span>
              </button>
            )}

          <div ref={menuRef} className="relative">
            <div className="join">
              <button
                type="button"
                disabled={isTransferring || isPaused || installingFileId !== null}
                onClick={() => onInstall(file, 'install')}
                className="btn btn-primary btn-sm join-item gap-1.5"
              >
                {isInstalling ? (
                  <>
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    <span>{t('queue.installing', 'Installing...')}</span>
                  </>
                ) : (
                  <>
                    <Download className="h-3.5 w-3.5" />
                    <span>{t('detail.install_btn', 'Install')}</span>
                  </>
                )}
              </button>
              <button
                type="button"
                disabled={isTransferring || isPaused || installingFileId !== null}
                aria-label={t('detail.install_options_label', 'More install options')}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                onClick={() => setMenuOpen((v) => !v)}
                className="btn btn-primary btn-sm btn-square join-item border-l border-primary-content/20 px-0"
              >
                <ChevronDown
                  className={`h-3.5 w-3.5 transition-transform duration-150 ${
                    menuOpen ? 'rotate-180' : ''
                  }`}
                  aria-hidden="true"
                />
              </button>
            </div>

            {menuOpen && (
              <div
                role="menu"
                className="absolute right-0 z-30 mt-1.5 w-60 rounded-lg border border-base-content/15 bg-base-100 p-1 shadow-lg"
              >
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    onInstall(file, 'install_exclusive');
                  }}
                  className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs font-medium text-base-content transition-colors hover:bg-base-200"
                >
                  <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-warning" aria-hidden="true" />
                  <span>{t('detail.install_exclusive_option', 'Install & Enable Only This')}</span>
                </button>
                <div className="my-1 border-t border-base-content/10" />
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    onInstall(file, 'download_only');
                  }}
                  className="flex w-full items-center gap-2 rounded-md px-2.5 py-2 text-left text-xs text-base-content/85 transition-colors hover:bg-base-200 hover:text-base-content"
                >
                  <Inbox className="h-3.5 w-3.5 shrink-0 text-base-content/60" aria-hidden="true" />
                  <span>{t('detail.download_only_option', 'Download Only (Mod Inbox)')}</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      {showProgressRow && matchingDownload && (
        <div className="space-y-1.5 pt-1">
          <div className="flex items-center justify-between gap-2 text-[11px]">
            <span className={isPaused ? 'text-warning' : 'text-primary'}>
              {matchingDownload.status === 'requested'
                ? t('detail.queued_btn')
                : isPaused
                  ? t('detail.paused_btn')
                  : t('detail.downloading_btn')}
            </span>

            <div className="flex items-center gap-1.5">
              <span className="font-mono text-base-content tabular-nums">{pct}%</span>
              {matchingDownload.status === 'in_progress' && matchingDownload.can_resume && (
                <button
                  type="button"
                  aria-label={t('detail.pause')}
                  title={t('detail.pause')}
                  disabled={pausePending}
                  onClick={() => onPause(matchingDownload.id)}
                  className="btn btn-ghost btn-xs btn-square"
                >
                  <Pause className="h-3 w-3" />
                </button>
              )}
              {isPaused && (
                <button
                  type="button"
                  aria-label={t('detail.resume')}
                  title={t('detail.resume')}
                  disabled={resumePending}
                  onClick={() => onResume(matchingDownload.id)}
                  className="btn btn-ghost btn-xs btn-square text-primary"
                >
                  <Play className="h-3 w-3" />
                </button>
              )}
              <button
                type="button"
                aria-label={t('detail.cancel')}
                title={t('detail.cancel')}
                disabled={cancelPending}
                onClick={() => onCancel(matchingDownload.id)}
                className="btn btn-ghost btn-xs btn-square text-error"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          </div>
          <progress
            className={`progress h-1.5 w-full ${isPaused ? 'progress-warning' : 'progress-primary'}`}
            value={pct}
            max={100}
          />
        </div>
      )}

      {matchingDownload?.status === 'failed' && (
        <div className="flex items-center gap-1.5 pt-1 text-[11px] text-error">
          <AlertCircle className="h-3.5 w-3.5 shrink-0" />
          <span>{matchingDownload.error_msg || t('detail.download_failed')}</span>
        </div>
      )}

      {file.has_contents && <FileContentsTree fileId={file.id} />}
    </div>
  );
}
